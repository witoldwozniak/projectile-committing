//! PDFs for the scenes and tests, written here from nothing.

use reader_core::{CancelToken, Document, RenderRequest};

/// A4, in points.
const PAGE: (f32, f32) = (595.0, 842.0);
const MARGIN: f32 = 72.0;

/// Collects the objects of a file and writes the table that says where each one is.
#[derive(Default)]
struct Writer {
    objects: Vec<Vec<u8>>,
}

impl Writer {
    /// Adds an object and returns its number.
    fn add(&mut self, object: impl Into<Vec<u8>>) -> usize {
        self.objects.push(object.into());
        self.objects.len()
    }

    fn stream(&mut self, about: &str, data: &[u8]) -> usize {
        let mut object = format!("<< {about} /Length {} >>\nstream\n", data.len()).into_bytes();
        object.extend_from_slice(data);
        object.extend_from_slice(b"\nendstream");
        self.add(object)
    }

    /// The file. `pages` are the numbers of the page objects, which name `parent` as their parent.
    fn finish(mut self, parent: usize, pages: &[usize]) -> Vec<u8> {
        let kids: Vec<String> = pages.iter().map(|page| format!("{page} 0 R")).collect();
        self.objects[parent - 1] =
            format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")).into_bytes();
        let root = self.add(format!("<< /Type /Catalog /Pages {parent} 0 R >>"));
        let mut file = b"%PDF-1.7\n".to_vec();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", self.objects.len() + 1);
        for (at, object) in self.objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", file.len());
            file.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
            file.extend_from_slice(object);
            file.extend_from_slice(b"\nendobj\n");
        }
        let start = file.len();
        let size = self.objects.len() + 1;
        file.extend_from_slice(table.as_bytes());
        file.extend_from_slice(
            format!("trailer\n<< /Size {size} /Root {root} 0 R >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
        );
        file
    }
}

/// A link on a page: its place from the bottom left, and what it does.
struct Link {
    place: [f32; 4],
    action: String,
}

fn page(writer: &mut Writer, parent: usize, resources: &str, content: &[u8], links: &[Link]) -> usize {
    let content = writer.stream("", content);
    let links: Vec<String> = links
        .iter()
        .map(|Link { place: [x0, y0, x1, y1], action }| {
            let annotation = "/Type /Annot /Subtype /Link /Border [0 0 0]";
            let number = writer.add(format!("<< {annotation} /Rect [{x0} {y0} {x1} {y1}] /A << {action} >> >>"));
            format!("{number} 0 R")
        })
        .collect();
    let (w, h) = PAGE;
    writer.add(format!(
        "<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 {w} {h}] /Resources << {resources} >> \
         /Contents {content} 0 R /Annots [{}] >>",
        links.join(" ")
    ))
}

const SENTENCES: [&str; 7] = [
    "The keeper lights the lamp half an hour before sunset and puts it out at sunrise.",
    "Each watch writes down the wind, the state of the sea and every ship that passes.",
    "The lens is cleaned with a dry cloth, always from the top to the bottom.",
    "When fog comes in, the horn sounds every two minutes until the far shore can be seen.",
    "Oil is kept in the lower store, away from the stairs and from the stove.",
    "The clockwork that turns the lens is wound by hand every three hours.",
    "A boat that asks for help is answered first and written down after.",
];

/// Where the link to a web page is, on the first page of [`long`]: from the top left, in points.
#[cfg(test)]
pub const WEB_LINK: (f32, f32) = (120.0, 794.0);
/// Where the link to page 7 is.
#[cfg(test)]
pub const PAGE_LINK: (f32, f32) = (320.0, 794.0);
/// Where a link is that asks to run a program.
#[cfg(test)]
pub const LAUNCH_LINK: (f32, f32) = (480.0, 794.0);

/// A handbook of `pages` pages with text. The word "beacon" stands on every fifth page, once.
pub fn long(pages: usize) -> Vec<u8> {
    let mut writer = Writer::default();
    let parent = writer.add("");
    let font = |name| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>");
    let (body, bold) = (writer.add(font("Times-Roman")), writer.add(font("Helvetica-Bold")));
    let resources = format!("/Font << /F1 {body} 0 R /F2 {bold} 0 R >>");
    let mut numbers = Vec::new();
    for at in 0..pages {
        let mut content = String::new();
        let mut write = |font: &str, size: f32, x: f32, y: f32, words: &str| {
            content += &format!("BT /{font} {size} Tf {x} {y} Td ({words}) Tj ET\n");
        };
        if at == 0 {
            write("F2", 26.0, MARGIN, PAGE.1 - 110.0, "The keeper's handbook");
        } else {
            write("F2", 18.0, MARGIN, PAGE.1 - 100.0, &format!("{at}. Night {at} of the watch"));
        }
        let mut y = PAGE.1 - 150.0;
        for paragraph in 0..5 {
            for line in 0..5 {
                write("F1", 12.0, MARGIN, y, SENTENCES[(at * 3 + paragraph * 2 + line) % SENTENCES.len()]);
                y -= 17.0;
            }
            y -= 14.0;
        }
        if at % 5 == 4 {
            write("F1", 12.0, MARGIN, y, "The beacon on the north rock is checked on this day.");
        }
        write("F1", 10.0, PAGE.0 / 2.0 - 4.0, 28.0, &(at + 1).to_string());
        let mut links = Vec::new();
        if at == 0 {
            content += "0.1 0.3 0.7 rg\n";
            let mut link = |x: f32, words: &str, action: &str| {
                content += &format!("BT /F1 12 Tf {x} 44 Td ({words}) Tj ET\n");
                links.push(Link { place: [x, 38.0, x + 110.0, 58.0], action: action.to_owned() });
            };
            link(MARGIN, "The tide tables", "/S /URI /URI (https://example.org/tides)");
            link(270.0, "Go to page 7", "/S /GoTo /D [6 /Fit]");
            link(430.0, "Start the horn", "/S /Launch /F (horn.sh)");
        }
        numbers.push(page(&mut writer, parent, &resources, content.as_bytes(), &links));
    }
    writer.finish(parent, &numbers)
}

/// The first pages of [`long`] as a scanner makes them: a gray picture for each, a little crooked and without text.
pub fn scanned(pages: usize) -> Vec<u8> {
    let text = Document::from_bytes(long(pages), None).expect("a file from here opens");
    let mut writer = Writer::default();
    let parent = writer.add("");
    let numbers: Vec<usize> = (0..pages)
        .map(|at| {
            let drawn = text.render(&RenderRequest::page(at, 2.0), &CancelToken::new()).expect("and draws");
            // Paper that isn't quite white, with grain that is the same every time.
            let mut grain = 0x2545_f491_u32;
            let gray: Vec<u8> = drawn
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| {
                    grain ^= grain << 13;
                    grain ^= grain >> 17;
                    grain ^= grain << 5;
                    (40.0 + f32::from(pixel[1]) * 0.76) as u8 + (grain % 14) as u8
                })
                .collect();
            let about = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8",
                drawn.width, drawn.height
            );
            let picture = writer.stream(&about, &gray);
            let turn = [0.012_f32, -0.008][at % 2];
            let (sin, cos) = turn.sin_cos();
            let (w, h) = PAGE;
            let place = format!("q {} {} {} {} 4 -4 cm /Scan Do Q", w * cos, w * sin, -h * sin, h * cos);
            page(&mut writer, parent, &format!("/XObject << /Scan {picture} 0 R >>"), place.as_bytes(), &[])
        })
        .collect();
    writer.finish(parent, &numbers)
}

/// A file that opens only with a password.
#[cfg(test)]
pub fn locked() -> Vec<u8> {
    let nothing = "00".repeat(32);
    let lock =
        format!("/Encrypt << /Filter /Standard /V 1 /R 2 /P -4 /O <{nothing}> /U <{nothing}> >> /ID [<00> <00>]");
    let open = String::from_utf8(long(1)).expect("it is plain text");
    open.replace("trailer\n<< ", &format!("trailer\n<< {lock} ")).into_bytes()
}

/// One page with text in Polish, a word that is broken at a soft hyphen, and links whose text is `words` and that lead to
/// `address`, one below the other from [`LINKS`] on.
pub fn letters(links: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = Writer::default();
    let parent = writer.add("");
    // Letters by their names, as many programs write those that aren't in the usual tables.
    let names = "/Encoding << /Type /Encoding /Differences [1 /lslash /aogonek /eogonek /zacute /softhyphen] >>";
    let font = writer.add(format!("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica {names} >>"));
    let mut content = String::from("BT /F1 14 Tf 72 700 Td (Na jeziorze \\001ab\\003d\\004.) Tj ET\n");
    content += "BT /F1 14 Tf 72 660 Td (The light\\005) Tj 0 -18 Td (house stands.) Tj ET\n";
    let mut placed = Vec::new();
    for (nth, (words, address)) in links.iter().enumerate() {
        let y = PAGE.1 - LINKS.1 - 30.0 * nth as f32;
        content += &format!("BT /F1 12 Tf 72 {y} Td ({words}) Tj ET\n");
        let action = format!("/S /URI /URI ({address})");
        placed.push(Link { place: [70.0, y - 6.0, 400.0, y + 14.0], action });
    }
    let page = page(&mut writer, parent, &format!("/Font << /F1 {font} 0 R >>"), content.as_bytes(), &placed);
    writer.finish(parent, &[page])
}

/// Where the first link of [`letters`] is, from the top left. The next ones are 30 points lower each.
pub const LINKS: (f32, f32) = (90.0, 260.0);

/// How many letters a page of [`crowded`] has, and as many links.
#[cfg(test)]
pub const CROWD: usize = 20_000;

/// Two pages with very many small letters "a", each a little higher or lower than the one before, and each with a link.
#[cfg(test)]
pub fn crowded() -> Vec<u8> {
    let mut writer = Writer::default();
    let parent = writer.add("");
    let font = writer.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let mut content = String::from("BT /F1 2 Tf\n");
    let mut links = Vec::new();
    for at in 0..CROWD {
        let (x, y) = (20.0 + (at % 160) as f32 * 3.4, 20.0 + (at / 160) as f32 * 6.0 + (at % 2) as f32 * 3.0);
        content += &format!("1 0 0 1 {x} {y} Tm (a) Tj\n");
        links.push(Link { place: [x, y, x + 2.0, y + 2.0], action: "/S /GoTo /D [0 /Fit]".into() });
    }
    content += "ET";
    let resources = format!("/Font << /F1 {font} 0 R >>");
    let pages = [&links[..], &[]].map(|links| page(&mut writer, parent, &resources, content.as_bytes(), links));
    writer.finish(parent, &pages)
}

/// Good pages, and the third with 180,000 areas with round edges, as a large map has them. The memory of the process isn't
/// enough for four tiles of it at once, and is for one.
#[cfg(test)]
pub fn heavy() -> Vec<u8> {
    curved(180_000, "f")
}

/// Good pages, and the third with 60,000 curves. Drawing it takes a while.
#[cfg(test)]
pub fn map() -> Vec<u8> {
    curved(60_000, "S")
}

#[cfg(test)]
fn curved(count: u64, how: &str) -> Vec<u8> {
    let mut curves = String::from("0.2 w\n");
    for at in 0..count {
        let (x, y) = (at * 7919 % 560, at * 104_729 % 800);
        curves += &format!("{x} {y} m {} {} {} {} {} {} c {how}\n", x + 9, y + 31, x + 27, y, x + 35, y + 40);
    }
    let mut writer = Writer::default();
    let parent = writer.add("");
    let pages = [&b""[..], b"", curves.as_bytes(), b""].map(|content| page(&mut writer, parent, "", content, &[]));
    writer.finish(parent, &pages)
}

/// How a file that is made to do harm ends.
#[cfg(test)]
#[derive(Debug, PartialEq)]
pub enum Ends {
    /// It is shown like any other.
    Shown,
    /// Its last page says that something is missing.
    Noted,
    /// Its last page ends the process, and says so. The others are shown.
    Without,
    /// One of these two, depending on how fast the computer is.
    Either,
    /// It isn't opened.
    Refused,
}

/// [`long`] with six pages as other programs write it, with the list of its pages at the beginning, and cut in the middle
/// of what is on them.
pub fn cut() -> Vec<u8> {
    let whole = String::from_utf8(long(6)).expect("it is plain text");
    let objects = whole.split_once("xref\n").expect("it has a table").0;
    let (head, objects) = objects.split_once('\n').expect("it has a first line");
    let mut objects: Vec<&str> = objects.split_inclusive("\nendobj\n").collect();
    // What says which pages there are, the pages themselves, and then the rest.
    objects.sort_by_key(|object| match object {
        object if object.contains("/Type /Catalog") || object.contains("/Type /Pages") => 0,
        object if object.contains("/Type /Page") || object.contains("/Type /Font") => 1,
        _ => 2,
    });
    let mut file = format!("{head}\n{}", objects.concat());
    file.truncate(file.len() / 2);
    file.into_bytes()
}

/// One page whose content is `contents`, where "C0" is the first of `streams`: what is said about it, and its bytes.
#[cfg(test)]
pub fn contents(contents: &str, streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = Writer::default();
    let parent = writer.add("");
    let mut named = contents.to_owned();
    for (at, (about, bytes)) in streams.iter().enumerate() {
        named = named.replace(&format!("C{at}"), &format!("{} 0 R", writer.stream(about, bytes)));
    }
    let page = writer.add(format!("<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 595 842] /Contents {named} >>"));
    writer.finish(parent, &[page])
}

/// Files made to do harm: what each does, the file, and how that ends.
#[cfg(test)]
pub fn hostile() -> Vec<(&'static str, Vec<u8>, Ends)> {
    use std::io::Write;

    fn packed(bytes: &[u8]) -> Vec<u8> {
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(bytes).expect("into memory");
        packer.finish().expect("into memory")
    }
    /// More than a GiB of `byte`, packed twice into a few kilobytes.
    fn bomb(byte: u8) -> Vec<u8> {
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let piece = vec![byte; 1 << 20];
        (0..1100).for_each(|_| packer.write_all(&piece).expect("into memory"));
        packed(&packer.finish().expect("into memory"))
    }
    const TWICE: &str = "/Filter [/FlateDecode /FlateDecode]";
    /// Eight good pages, and then one with `resources` that draws `content`.
    fn one(make: impl Fn(&mut Writer) -> (String, usize)) -> Vec<u8> {
        let mut writer = Writer::default();
        let parent = writer.add("");
        let (resources, content) = make(&mut writer);
        let page = writer.add(format!(
            "<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 595 842] /Resources << {resources} >> \
             /Contents {content} 0 R >>"
        ));
        let empty = format!("<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 595 842] >>");
        let mut pages: Vec<usize> = (0..8).map(|_| writer.add(empty.clone())).collect();
        pages.push(page);
        writer.finish(parent, &pages)
    }
    /// [`long`] with other words in it.
    fn changed(from: &str, to: &str) -> Vec<u8> {
        let whole = String::from_utf8(long(3)).expect("it is plain text");
        assert!(whole.contains(from), "{from}");
        whole.replace(from, to).into_bytes()
    }

    // Packing takes seconds, so both are made at once.
    let (commands, spaces) = std::thread::scope(|scope| {
        let spaces = scope.spawn(|| bomb(b' '));
        (bomb(b'q'), spaces.join().expect("it is packed"))
    });
    let picture = |bytes: Vec<u8>, side: usize| {
        one(move |writer| {
            let about = format!(
                "/Type /XObject /Subtype /Image /Width {side} /Height {side} /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 {TWICE}"
            );
            let picture = writer.stream(&about, &bytes);
            (format!("/XObject << /P {picture} 0 R >>"), writer.stream("", b"q 595 0 0 842 0 0 cm /P Do Q"))
        })
    };
    // Each form draws the next one `times` times, and the last one itself.
    let forms = |deep: usize, times: usize, draws: &'static str| {
        one(move |writer| {
            let first = writer.objects.len() + 1;
            for at in 0..deep {
                let next = first + (at + 1).min(deep - 1);
                let about = format!(
                    "/Type /XObject /Subtype /Form /BBox [0 0 595 842] /Resources << /XObject << /F {next} 0 R >> >>"
                );
                writer.stream(&about, format!("/F Do {draws}").repeat(times).as_bytes());
            }
            (format!("/XObject << /F {first} 0 R >>"), writer.stream("", b"/F Do"))
        })
    };
    // A string of 400 million letters.
    let letters = {
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(b"BT /F1 9 Tf (").expect("into memory");
        let piece = vec![b'a'; 1 << 20];
        (0..400).for_each(|_| packer.write_all(&piece).expect("into memory"));
        packer.write_all(b") Tj ET").expect("into memory");
        let letters = packed(&packer.finish().expect("into memory"));
        one(move |writer| {
            let font = writer.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
            (format!("/Font << /F1 {font} 0 R >>"), writer.stream(TWICE, &letters))
        })
    };
    // Each action names the next one 30 times.
    let actions = {
        let mut chain = String::new();
        for at in 0..14 {
            let next = format!("{} 0 R ", 900 + at + 1).repeat(30);
            chain += &format!("{} 0 obj\n<< /S /GoTo /D [0 /Fit] /Next [{next}] >>\nendobj\n", 900 + at);
        }
        chain += "914 0 obj\n<< /S /GoTo /D [0 /Fit] >>\nendobj\n";
        // Without its table the file is read from the beginning to the end, which finds these too.
        let whole = String::from_utf8(long(3)).expect("it is plain text");
        let whole = whole.replace("/Type /Catalog", "/Type /Catalog /OpenAction 900 0 R");
        let (objects, end) = whole.split_once("xref\n").expect("it has a table");
        let trailer = end.split_once("trailer").expect("and a trailer").1;
        let trailer = trailer.split_once("startxref").expect("and its place").0;
        format!("{objects}{chain}trailer{trailer}\n%%EOF").into_bytes()
    };
    vec![
        (
            "a page that unpacks to more than a GiB",
            one(|writer| (String::new(), writer.stream(TWICE, &spaces))),
            Ends::Without,
        ),
        ("a page of endless commands", one(|writer| (String::new(), writer.stream(TWICE, &commands))), Ends::Without),
        ("a picture of 60000 by 60000", picture(commands.clone(), 60_000), Ends::Without),
        ("forms that draw each other", forms(12, 10, "0 0 9 9 re f "), Ends::Either),
        ("a picture that says it is large", picture(packed(&packed(b"small")), 60_000), Ends::Noted),
        ("empty forms that never end", forms(14, 30, " "), Ends::Without),
        ("a string of 400 million letters", letters, Ends::Without),
        ("actions that never end", actions, Ends::Refused),
        ("a page tree that is its own child", changed("/Kids [", "/Kids [1 0 R "), Ends::Shown),
        ("a page tree of nothing but itself", changed("/Kids [", "/Kids [1 0 R] /Old ["), Ends::Refused),
        ("two billion pages", changed("/Count 3", "/Count 2000000000"), Ends::Shown),
        ("pages as wide as a country", changed("[0 0 595 842]", "[0 0 99999999999 99999999999]"), Ends::Refused),
        ("pages without a size", changed("[0 0 595 842]", "[0 0 0 0]"), Ends::Shown),
    ]
}

/// A file that is locked with a key that can't be.
#[cfg(test)]
pub fn locked_oddly() -> Vec<u8> {
    let locked = String::from_utf8(locked()).expect("it is plain text");
    locked.replace("/V 1 /R 2", "/V 5 /R 99").into_bytes()
}
