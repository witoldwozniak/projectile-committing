//! How much larger everything is drawn, because the text on the user's desktop is larger than usual. Rune knows it from
//! GNOME's settings (`Cx::system_text_scale`). KDE Plasma has no such number: there it is the size of the general font.

use std::path::PathBuf;

use rune::Cx;

/// The size of Plasma's general font, in points, when nobody changed it.
const USUAL: f32 = 10.0;
/// A font of another size than these isn't one that somebody reads, so it says nothing.
const READABLE: std::ops::RangeInclusive<f32> = 5.0..=40.0;
/// Outside of these the window couldn't be used.
const LEAST: f32 = 0.8;
const MOST: f32 = 2.0;

/// What Plasma's general font makes of it. It counts from the next start of the window.
pub fn by_plasma() -> f32 {
    let plasma = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| names.split(':').any(|name| name == "KDE"));
    let settings = plasma.then(settings).flatten();
    // Without the file, or without a font in it, nobody changed it.
    settings.and_then(|settings| std::fs::read_to_string(settings).ok()).and_then(|text| by_font(&text)).unwrap_or(1.0)
}

fn settings() -> Option<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|folder| folder.is_absolute());
    let config = folder("XDG_CONFIG_HOME").or_else(|| Some(folder("HOME")?.join(".config")))?;
    Some(config.join("kdeglobals"))
}

/// By the words of `kdeglobals`: `font=Noto Sans,12,-1,5,…` under `[General]`, where 12 is the size.
fn by_font(settings: &str) -> Option<f32> {
    let general = settings.lines().map(str::trim).skip_while(|line| *line != "[General]").skip(1);
    let mut general = general.take_while(|line| !line.starts_with('['));
    let font = general.find_map(|line| line.strip_prefix("font=").or_else(|| line.strip_prefix("font[$i]=")))?;
    let size: f32 = font.split(',').nth(1)?.trim().parse().ok()?;
    // One that is given in pixels has -1 here.
    READABLE.contains(&size).then_some(size / USUAL)
}

/// Draws everything in the size that the user `chose`, in percent. Without one it is by `more` larger than the desktop asks
/// for. Returns by how much that is, and how large the window is in the points that it has then: the larger they are, the
/// less fits.
pub fn draw<S>(cx: &mut Cx<S>, chose: Option<u16>, more: f32) -> (f32, [f32; 2]) {
    let larger = chose.map_or_else(|| cx.system_text_scale() * more, |percent| f32::from(percent) / 100.0);
    let larger = larger.clamp(LEAST, MOST);
    cx.zoom(larger);
    // Rune counts it in these points already. Right after a change it still has the old ones, and then the view is built again.
    (larger, cx.window_size().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_general_font_of_plasma_says_how_large() {
        let font = |font: &str| {
            by_font(&format!("[Colors:View]\nfont=X,40\n\n[General]\nName=Breeze\n{font}\n[KDE]\nfont=Y,30\n"))
        };
        assert_eq!(font("font=Noto Sans,12,-1,5,50,0,0,0,0,0"), Some(1.2));
        assert_eq!(font("font=Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"), Some(1.0));
        assert_eq!(font("font=Inter,10.5,-1,5"), Some(1.05));
        let odd = ["font=X,0,-1", "font=X,200,-1", "font=X,NaN,-1", "font=X,inf,-1", "font=X,-1,16,5", "font=X,big"];
        for none in odd.into_iter().chain(["", "font=", "font=X", "menuFont=X,20"]) {
            assert_eq!(font(none), None, "{none}");
        }
    }
}
