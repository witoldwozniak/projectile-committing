//! What the engine does with a document, one page at a time.

use hayro_syntax::Filter;
use hayro_syntax::object::{Array, MaybeRef, Object, Stream};
use reader_core::{
    CancelToken, Document, ErrorKind, Granularity, LinkTarget, NamedAction, PageKind, PixelRect, Point, Query, Rect,
    RenderRequest, Repair, SearchOptions, Selection, TextPage, TextPos,
};

use crate::wire::{LINKS, Link, MARKS, Missing, Say, TILE, Tile, To, Wants, Why};

/// No page is this wide or tall, in points: a kilometer. Larger numbers can't be laid out.
const LARGEST: f32 = 2_834_646.0;

/// The document, the size of each page, and whether the end of the file is missing.
type Opened = Result<(Document, Vec<[f32; 2]>, bool), Why>;

pub fn open(bytes: Vec<u8>) -> Opened {
    let doc = Document::from_bytes(bytes, None).map_err(|problem| match problem.kind {
        // The engine has one kind for both, and only its words tell them apart.
        ErrorKind::Encrypted if problem.message.starts_with("cannot decrypt") => Why::Key,
        ErrorKind::Encrypted => Why::Locked,
        ErrorKind::Truncated => Why::Cut,
        _ => Why::NoPdf,
    })?;
    let sizes: Vec<[f32; 2]> = doc.page_sizes().into_iter().map(|size| [size.w, size.h]).collect();
    if sizes.is_empty() {
        return Err(Why::Cut);
    }
    let fits = |side: &f32| (0.0..LARGEST).contains(side);
    if !sizes.iter().flatten().all(fits) {
        return Err(Why::TooWide);
    }
    let cut = is_cut(&doc);
    Ok((doc, sizes, cut))
}

/// A tile and its colors. `None` when the page can't be drawn or doesn't reach that far.
pub fn draw(doc: &Document, tile: Tile) -> Option<(Say, Vec<u8>)> {
    let request = RenderRequest::page(tile.page, tile.scale());
    let request = match tile.part {
        Some((column, row)) => request.region(PixelRect::new(column * TILE, row * TILE, TILE, TILE)),
        None => request,
    };
    let drawn = doc.render(&request, &CancelToken::new()).ok()?;
    let first: [u8; 4] = *drawn.data.first_chunk()?;
    let color = drawn.data.as_chunks::<4>().0.iter().all(|pixel| *pixel == first).then_some(first);
    let say = Say::Tile { tile, size: (drawn.width, drawn.height), color, cut: drawn.truncated };
    Some((say, if color.is_some() { Vec::new() } else { drawn.data }))
}

pub fn page(doc: &Document, page: usize) -> Say {
    let words = doc.text_page(page).ok();
    // One with a place that can't be is no link, and costs the others nothing.
    let good = |place: &[f32; 4]| place.iter().all(|edge| edge.is_finite());
    let links = doc.links(page).into_iter().filter(|link| good(&link.rect)).take(LINKS).map(|link| {
        let place = link.rect;
        let words = words.as_ref().map(|words| under(words, place)).unwrap_or_default();
        Link { place, to: to(link.target), words }
    });
    let picture = doc.analyze(page).is_ok_and(|page| page.kind == PageKind::ImageOnly);
    Say::Page { page, links: links.collect(), picture, missing: missing(doc, page) }
}

/// The text in `place`.
fn under(words: &TextPage, [x0, y0, x1, y1]: [f32; 4]) -> String {
    let inside = |at: usize| {
        let place = words.chars[at].quad.bbox().center();
        (x0..=x1).contains(&place.x) && (y0..=y1).contains(&place.y)
    };
    let letters = (0..words.chars.len()).filter(|at| inside(*at)).map(|at| words.chars[at].c);
    // More than anybody reads before a click.
    letters.take(500).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn to(target: LinkTarget) -> To {
    match target {
        LinkTarget::Page { page, top } => To::Page { page, top: top.filter(|top| top.is_finite()) },
        LinkTarget::Uri(address) => To::Address(address),
        LinkTarget::Named(NamedAction::PrevPage) => To::Before,
        LinkTarget::Named(NamedAction::NextPage) => To::Next,
        LinkTarget::Named(NamedAction::FirstPage) => To::First,
        LinkTarget::Named(NamedAction::LastPage) => To::Last,
        LinkTarget::Named(NamedAction::GoBack) => To::Back,
        LinkTarget::Named(NamedAction::GoForward) => To::Forward,
        LinkTarget::Named(_) => To::Other(Wants::Command),
        LinkTarget::GoToR { .. } => To::Other(Wants::File),
        LinkTarget::Media(_) => To::Other(Wants::Play),
        LinkTarget::SetOcgState(_) => To::Other(Wants::Layer),
        LinkTarget::JavaScript(_) => To::Other(Wants::Script),
        LinkTarget::SubmitForm { .. } => To::Other(Wants::Form),
        LinkTarget::Launch { .. } => To::Other(Wants::Program),
        LinkTarget::View3D { .. } => To::Other(Wants::Model),
    }
}

/// Whether the end of the file is missing. The engine also thinks so when much else follows on it, as some servers and
/// programs leave it, and then nothing is lost.
fn is_cut(doc: &Document) -> bool {
    let pdf = doc.engine_pdf().expect("it was opened with this engine");
    doc.repairs().contains(&Repair::Truncated) && !has_end(pdf.data().as_ref())
}

/// Whether a file has its whole end, and no object of a later version behind it.
fn has_end(file: &[u8]) -> bool {
    const START: &[u8] = b"startxref";
    let Some(at) = file.windows(START.len()).rposition(|words| words == START) else { return false };
    let rest = file[at + START.len()..].trim_ascii_start();
    let number = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let Some(behind) = rest[number..].trim_ascii_start().strip_prefix(b"%%EOF") else { return false };
    // An object begins with two numbers, as in "12 0 obj".
    number > 0 && !behind.windows(5).any(|words| words[0].is_ascii_digit() && words[1..] == *b" obj")
}

/// Whether something of what `stream` packs can't be read. The engine takes what comes before that, without a word.
fn is_broken(stream: &Stream<'_>) -> bool {
    match stream.filters().first() {
        // Nothing is an empty page, and not a lost one.
        Some(Filter::FlateDecode) => !stream.raw_data().is_empty() && breaks_off(&stream.raw_data()),
        _ => stream.decoded_data().is_err(),
    }
}

/// Whether what is packed in `packed` has an error in it, or ends too early. A sum that is wrong or missing behind it loses
/// nothing.
fn breaks_off(packed: &[u8]) -> bool {
    // Two bytes say how it is packed, and some programs leave them out.
    let has_head = matches!(packed, [first, second, ..]
        if first & 0x0f == 8 && (u16::from(*first) << 8 | u16::from(*second)) % 31 == 0);
    let packed = if has_head { &packed[2..] } else { packed };
    let mut unpacks = flate2::Decompress::new(false);
    let mut out = vec![0; 1 << 16];
    while unpacks.total_out() < hayro_syntax::max_decoded_len() as u64 {
        let before = (unpacks.total_in(), unpacks.total_out());
        // It never takes more than there is.
        let rest = &packed[before.0 as usize..];
        match unpacks.decompress(rest, &mut out, flate2::FlushDecompress::None) {
            Ok(flate2::Status::StreamEnd) => return false,
            // Some programs write no end, but only this mark of a part that is complete.
            Ok(_) if (unpacks.total_in(), unpacks.total_out()) == before => {
                return !packed.trim_ascii_end().ends_with(&[0, 0, 0xff, 0xff]);
            }
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    false
}

/// Why something of `page` isn't drawn, if that is so. The engine leaves it out without a word.
fn missing(doc: &Document, page: usize) -> Option<Missing> {
    let limit = hayro_syntax::max_decoded_len();
    let pdf = doc.engine_pdf().expect("it was opened with this engine");
    let Some(page) = pdf.pages().get(page) else { return Some(Missing::Damaged) };
    let raw = page.raw();
    // Several streams can make up the content, and those that can't be read are skipped.
    let lost = |parts: Array<'_>| {
        let named = parts.raw_iter().filter(|part| part.as_obj_ref().is_some()).count();
        named != parts.iter::<Stream<'_>>().count() || parts.iter::<Stream<'_>>().any(|part| is_broken(&part))
    };
    let damaged = match page.page_stream() {
        Some(content) if content.len() >= limit => return Some(Missing::Large),
        Some(_) => match raw.get::<Array<'_>>(b"Contents") {
            Some(parts) => lost(parts),
            None => raw.get::<Stream<'_>>(b"Contents").is_some_and(|only| is_broken(&only)),
        },
        // Nothing is meant to be there when it says "null".
        None => {
            raw.get_raw::<Object<'_>>(b"Contents").is_some_and(|it| !matches!(it, MaybeRef::NotRef(Object::Null(_))))
        }
    };
    let pictures = &page.resources().x_objects;
    let mut gone = false;
    for name in pictures.keys() {
        match pictures.get::<Stream<'_>>(&*name) {
            Some(picture) => {
                let side = |name: &[u8]| picture.dict().get::<u32>(name).unwrap_or(0) as usize;
                if side(b"Width").saturating_mul(side(b"Height")) >= limit {
                    return Some(Missing::Large);
                }
            }
            None => gone = true,
        }
    }
    // A page may name pictures that it doesn't draw, so one that isn't there says something only in a file that is cut.
    (damaged || gone && is_cut(doc)).then_some(Missing::Damaged)
}

pub fn select(doc: &Document, page: usize, [x, y]: [f32; 2], clicks: u32) -> Option<Selection> {
    let words = doc.text_page(page).ok()?;
    let at = Point::new(x, y);
    let (from, by) = match clicks {
        0 | 1 => (Some(words.caret_at(at)), Granularity::Char),
        2 => (words.char_near(at), Granularity::Word),
        _ => (words.char_near(at), Granularity::Line),
    };
    Some(Selection::start(&words, from?, by))
}

pub fn extend(doc: &Document, selection: &mut Selection, page: usize, [x, y]: [f32; 2]) {
    if let Ok(words) = doc.text_page(page) {
        selection.extend(&words, words.caret_at(Point::new(x, y)));
    }
}

pub fn all(doc: &Document) -> Selection {
    let end = TextPos::new(doc.page_count() - 1, usize::MAX);
    Selection { anchor_start: TextPos::new(0, 0), anchor_end: end, focus: end, granularity: Granularity::Char }
}

fn selected(
    doc: &Document,
    selection: &Selection,
    page: usize,
) -> Option<(std::sync::Arc<TextPage>, std::ops::Range<usize>)> {
    let words = doc.text_page(page).ok()?;
    let range = selection.page_range(page, words.chars.len())?;
    Some((words, range))
}

pub fn places(doc: &Document, selection: &Selection, page: usize) -> Vec<[f32; 4]> {
    selected(doc, selection, page).map_or_else(Vec::new, |(words, range)| flat(words.range_rects(range)))
}

pub fn words(doc: &Document, selection: &Selection, page: usize) -> String {
    selected(doc, selection, page).map_or_else(String::new, |(words, range)| words.text_range(range))
}

fn flat(rects: Vec<Rect>) -> Vec<[f32; 4]> {
    let rects = rects.into_iter().map(|rect| [rect.x0, rect.y0, rect.x1, rect.y1]);
    rects.filter(|rect| rect.iter().all(|edge| edge.is_finite())).take(MARKS).collect()
}

/// Letters that people also write without their stroke, and that Unicode doesn't take apart as it does "é".
const STROKES: [(char, char); 4] = [('l', 'ł'), ('o', 'ø'), ('d', 'đ'), ('h', 'ħ')];

/// `None` when nothing is searched.
pub fn query(words: &str) -> Option<Query> {
    // A soft hyphen is where a word may be broken, and not a letter of it.
    let words: String = words.chars().filter(|c| *c != '\u{ad}').collect::<String>().to_lowercase();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut pattern = String::new();
    for letter in words.chars() {
        match STROKES.iter().find(|(plain, stroke)| letter == *plain || letter == *stroke) {
            Some((plain, stroke)) => pattern.extend(['[', *plain, *stroke, ']']),
            // Everything else that isn't a letter or a digit could mean something in a pattern.
            None if letter.is_alphanumeric() || letter == ' ' => pattern.push(letter),
            None if letter.is_ascii() => pattern.extend(['\\', letter]),
            None => pattern.push(letter),
        }
    }
    let options = SearchOptions { ignore_diacritics: true, regex: true, ..SearchOptions::default() };
    (!pattern.is_empty()).then(|| Query::new(&pattern, options).expect("a pattern of letters"))
}

pub fn find(doc: &Document, query: &Query, page: usize) -> usize {
    doc.find_on_page(page, query, 0).map_or(0, |(count, _)| count)
}

pub fn marks(doc: &Document, query: &Query, page: usize, first: usize) -> Vec<Vec<[f32; 4]>> {
    let matches = doc.find_on_page(page, query, usize::MAX).map(|(_, matches)| matches).unwrap_or_default();
    let some = &matches[first.min(matches.len())..(first + MARKS).min(matches.len())];
    let hits = doc.resolve_matches(page, some).unwrap_or_default();
    hits.into_iter().map(|hit| flat(hit.rects)).collect()
}
