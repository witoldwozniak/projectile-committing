//! The files of the page, which `crates/phone/build.ts` makes. They are read once at the start, so no request can name a
//! file that isn't one of them. Anybody who reaches this program gets them: they hold nothing of the user's.

use std::collections::HashMap;
use std::path::Path;

use hyper::body::Bytes;

pub struct File {
    pub mime: &'static str,
    plain: Bytes,
    brotli: Option<Bytes>,
    gzip: Option<Bytes>,
}

pub struct Page(HashMap<String, File>);

fn mime(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "webmanifest" => "application/manifest+json",
        _ => return None,
    })
}

impl Page {
    pub fn read(folder: &Path) -> Result<Page, String> {
        let missing = "Build it with `bun crates/phone/build.ts`, or say where it is with --page.";
        let mut files = HashMap::new();
        add(&mut files, folder, "").map_err(|problem| {
            format!("The page for the phone can't be read in {}: {problem}. {missing}", folder.display())
        })?;
        if !files.contains_key("index.html") {
            return Err(format!("There is no page for the phone in {}. {missing}", folder.display()));
        }
        Ok(Page(files))
    }

    /// `path` starts with a slash.
    pub fn file(&self, path: &str) -> Option<&File> {
        self.0.get(if path == "/" { "index.html" } else { path.strip_prefix('/')? })
    }
}

fn add(files: &mut HashMap<String, File>, folder: &Path, before: &str) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{before}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            add(files, &entry.path(), &format!("{name}/"))?;
        } else if let Some(mime) = mime(&name) {
            let packed = |ending: &str| {
                let mut path = entry.path().into_os_string();
                path.push(ending);
                std::fs::read(path).ok().map(Bytes::from)
            };
            let plain = std::fs::read(entry.path())?.into();
            files.insert(name, File { mime, plain, brotli: packed(".br"), gzip: packed(".gz") });
        }
    }
    Ok(())
}

impl File {
    /// The smallest form that the browser takes, and what it is packed with.
    pub fn best(&self, accepted: &str) -> (Bytes, Option<&'static str>) {
        let takes = |name: &str| {
            accepted.split(',').any(|one| {
                let (known, quality) = one.split_once(';').unwrap_or((one, ""));
                known.trim() == name && !matches!(quality.trim(), "q=0" | "q=0.0")
            })
        };
        for (name, packed) in [("br", &self.brotli), ("gzip", &self.gzip)] {
            if let Some(packed) = packed.as_ref().filter(|_| takes(name)) {
                return (packed.clone(), Some(name));
            }
        }
        (self.plain.clone(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::tests::Folder;

    #[test]
    fn only_the_files_of_the_page_are_there() {
        let folder = Folder::new();
        std::fs::create_dir(folder.0.join("snippets")).unwrap();
        for name in ["index.html", "app.js", "app.js.br", "snippets/a.js", "secret.txt"] {
            std::fs::write(folder.0.join(name), name).unwrap();
        }
        let page = Page::read(&folder.0).unwrap();
        assert_eq!(page.file("/").unwrap().mime, "text/html; charset=utf-8");
        assert!(page.file("/snippets/a.js").is_some());
        for path in ["/secret.txt", "/app.js.br", "/snippets/../index.html", "/snippets", "//app.js", "", "app.js"] {
            assert!(page.file(path).is_none(), "{path}");
        }
        let app = page.file("/app.js").unwrap();
        assert_eq!(app.best("gzip, br;q=1.0"), ("app.js.br".into(), Some("br")));
        assert_eq!(app.best("gzip, br;q=0"), ("app.js".into(), None));
        assert!(Page::read(&folder.0.join("snippets")).is_err());
    }
}
