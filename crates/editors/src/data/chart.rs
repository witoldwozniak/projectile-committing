//! Counts up what a chart shows while the rows pass by, so that no more is kept than is drawn.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Cell, number};

/// The most bars. What is left goes into one that is called so.
const BARS: usize = 30;
/// The most values that are told apart before that.
const GROUPS: usize = 100_000;
/// The most points of a line.
const POINTS: usize = 400;
/// The most dots.
const DOTS: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// A bar for each value of `x`.
    Bars,
    /// Along the numbers or dates of `x`.
    Line,
    /// A dot for each row.
    Dots,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Sum,
    Mean,
    /// How many rows there are. Needs no `y`.
    Count,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Chart {
    pub form: Form,
    pub x: String,
    pub y: Vec<String>,
    pub how: How,
}

type Take<'a> = dyn FnMut(Vec<Cell>) -> Result<(), String> + 'a;
/// Hands every row to what it is given, with only the columns of the chart.
type Rows<'a> = dyn FnMut(&mut Take) -> Result<(), String> + 'a;

#[derive(Clone, Copy, Default)]
struct Total {
    sum: f64,
    count: u64,
}

impl Total {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.count += 1;
    }
    fn join(&mut self, other: Total) {
        self.sum += other.sum;
        self.count += other.count;
    }
    fn value(self, how: How) -> Option<f64> {
        match how {
            How::Count => Some(self.count as f64),
            _ if self.count == 0 => None,
            How::Sum => Some(self.sum),
            How::Mean => Some(self.sum / self.count as f64),
        }
    }
}

impl Chart {
    /// The columns that it needs, `x` first.
    pub fn columns(&self) -> Vec<String> {
        let y = if self.how == How::Count && self.form != Form::Dots { &[] } else { &self.y[..] };
        [std::slice::from_ref(&self.x), y].concat()
    }

    pub fn draw(&self, rows: &mut Rows) -> Result<Value, String> {
        if self.columns().len() == 1 && (self.how != How::Count || self.form == Form::Dots) {
            return Err("Pick a column of numbers to draw.".into());
        }
        match self.form {
            Form::Bars => self.bars(rows),
            Form::Line => self.line(rows),
            Form::Dots => self.dots(rows),
        }
    }

    fn many(&self) -> usize {
        (self.columns().len() - 1).max(1)
    }

    fn add(&self, totals: &mut [Total], cells: &[Cell]) {
        if self.columns().len() == 1 {
            totals[0].add(1.0);
        }
        for (total, cell) in totals.iter_mut().zip(&cells[1..]) {
            if let Some(value) = cell.number() {
                total.add(value);
            }
        }
    }

    fn values(&self, totals: &[Total]) -> Vec<Option<f64>> {
        totals.iter().map(|total| total.value(self.how)).collect()
    }

    fn bars(&self, rows: &mut Rows) -> Result<Value, String> {
        let mut places: HashMap<String, usize> = HashMap::new();
        let mut groups: Vec<(String, Vec<Total>)> = Vec::new();
        let many = self.many();
        rows(&mut |cells| {
            let name = cells[0].words();
            let at = match places.get(name) {
                Some(at) => *at,
                None if groups.len() == GROUPS => {
                    return Err(format!("\"{}\" has too many different values for bars.", self.x));
                }
                None => {
                    places.insert(name.to_owned(), groups.len());
                    groups.push((name.to_owned(), vec![Total::default(); many]));
                    groups.len() - 1
                }
            };
            self.add(&mut groups[at].1, &cells);
            Ok(())
        })?;
        let all = groups.len();
        let mut rest = None;
        if all > BARS {
            let size = |group: &(String, Vec<Total>)| group.1[0].value(self.how).unwrap_or(f64::NEG_INFINITY);
            groups.sort_by(|a, b| size(b).total_cmp(&size(a)));
            let small = groups.split_off(BARS);
            // The means of many values have no sum that means anything, but they have a mean.
            let mut totals = vec![Total::default(); many];
            small.iter().for_each(|(_, group)| totals.iter_mut().zip(group).for_each(|(total, one)| total.join(*one)));
            rest = Some(json!({ "count": small.len(), "y": self.values(&totals) }));
        }
        let bars: Vec<_> = groups.iter().map(|(name, totals)| json!({ "x": name, "y": self.values(totals) })).collect();
        Ok(json!({ "form": "bars", "bars": bars, "rest": rest, "series": self.series() }))
    }

    fn line(&self, rows: &mut Rows) -> Result<Value, String> {
        let many = self.many();
        // The first pass finds the ends, and keeps the points while there are few.
        let (mut least, mut most, mut dates, mut left_out) = (f64::INFINITY, f64::NEG_INFINITY, 0_u64, 0_u64);
        let mut places: HashMap<u64, Vec<Total>> = HashMap::new();
        let mut few = true;
        rows(&mut |cells| {
            let Some((x, date)) = along(&cells[0]) else {
                left_out += 1;
                return Ok(());
            };
            (least, most) = (least.min(x), most.max(x));
            dates += u64::from(date);
            if few {
                self.add(places.entry(x.to_bits()).or_insert_with(|| vec![Total::default(); many]), &cells);
                few = places.len() <= POINTS;
            }
            Ok(())
        })?;
        if least > most {
            return Err(format!("\"{}\" has no numbers or dates, so there is no line along it.", self.x));
        }
        let mut points: Vec<(f64, Vec<Total>)> =
            places.into_iter().map(|(bits, totals)| (f64::from_bits(bits), totals)).collect();
        if !few {
            // Too many: the second pass joins those that lie next to each other.
            let step = (most - least) / POINTS as f64;
            let mut joined = vec![(0.0, vec![Total::default(); many], 0_u64); POINTS];
            rows(&mut |cells| {
                if let Some((x, _)) = along(&cells[0]) {
                    let at = (((x - least) / step) as usize).min(POINTS - 1);
                    joined[at].0 += x - least;
                    joined[at].2 += 1;
                    self.add(&mut joined[at].1, &cells);
                }
                Ok(())
            })?;
            let full = joined.into_iter().filter(|(_, _, count)| *count > 0);
            points = full.map(|(sum, totals, count)| (least + sum / count as f64, totals)).collect();
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let points: Vec<_> = points.iter().map(|(x, totals)| json!({ "x": x, "y": self.values(totals) })).collect();
        Ok(json!({
            "form": "line", "points": points, "dates": dates > 0, "joined": !few, "left_out": left_out, "series": self.series(),
        }))
    }

    /// Every row has the same chance to be among the dots.
    fn dots(&self, rows: &mut Rows) -> Result<Value, String> {
        let mut dots: Vec<(f64, Vec<Option<f64>>)> = Vec::new();
        let (mut seen, mut dates, mut state) = (0_u64, false, 0x9e37_79b9_7f4a_7c15_u64);
        rows(&mut |cells| {
            let Some((x, date)) = along(&cells[0]) else { return Ok(()) };
            let y: Vec<_> = cells[1..].iter().map(Cell::number).collect();
            if y.iter().all(Option::is_none) {
                return Ok(());
            }
            dates |= date;
            seen += 1;
            if dots.len() < DOTS {
                dots.push((x, y));
                return Ok(());
            }
            // The same file always gives the same picture.
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if let Some(dot) = dots.get_mut((state % seen) as usize) {
                *dot = (x, y);
            }
            Ok(())
        })?;
        if dots.is_empty() {
            return Err("These two columns have no numbers in the same row.".into());
        }
        let shown: Vec<_> = dots.iter().map(|(x, y)| json!({ "x": x, "y": y })).collect();
        Ok(json!({ "form": "dots", "points": shown, "dates": dates, "seen": seen, "series": self.series() }))
    }

    fn series(&self) -> Vec<String> {
        let columns = self.columns();
        if columns.len() == 1 { vec!["Rows".to_owned()] } else { columns[1..].to_vec() }
    }
}

/// A number, or a date as milliseconds since 1970 with `true`.
fn along(cell: &Cell) -> Option<(f64, bool)> {
    let words = cell.words().trim();
    number(words).map(|n| (n, false)).or_else(|| date(words).map(|at| (at, true)))
}

/// `2026-12-28`, `2026-12`, and either with a time behind it, whose zone is left out.
fn date(text: &str) -> Option<f64> {
    let (day, time) = text.split_once(['T', ' ']).unwrap_or((text, ""));
    let mut parts = day.split('-');
    let (year, month) =
        (parts.next().filter(|year| year.len() == 4)?.parse::<i64>().ok()?, parts.next()?.parse::<i64>().ok()?);
    let day = parts.next().map_or(Some(1), |day| day.parse::<i64>().ok())?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970, with years that start in March so that a leap day is the last.
    let year = year - i64::from(month <= 2);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + day_of_year - 719_468;
    let mut seconds = 0.0;
    let clock = time.trim_end_matches('Z').split(['+', '-']).next().unwrap_or_default();
    for (part, worth) in clock.split(':').zip([3600.0, 60.0, 1.0]) {
        if !part.is_empty() {
            seconds += part.parse::<f64>().ok()? * worth;
        }
    }
    Some((days as f64 * 86_400.0 + seconds) * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_counted_from_1970() {
        assert_eq!(date("1970-01-01"), Some(0.0));
        assert_eq!(date("2024-02-29"), Some(1_709_164_800_000.0));
        assert_eq!(date("2024-03-01T01:30:00Z"), Some(1_709_256_600_000.0));
        for odd in ["12-01-2024", "2024-13-01", "2024", "", "2024-01-01-01", "soon-01-01"] {
            assert_eq!(date(odd), None, "{odd}");
        }
    }
}
