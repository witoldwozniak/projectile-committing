//! What the user sees of a file, and the file as both had it last. Whether they are the same is asked for every open file
//! before each frame, and a file can have 100,000 lines. So they are compared only when one of them is replaced.

#[derive(Clone, Debug)]
pub struct Texts {
    text: String,
    base: String,
    differ: bool,
}

#[cfg(test)]
thread_local! {
    /// How often this thread compared two whole texts.
    pub static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn differ(text: &str, base: &str) -> bool {
    #[cfg(test)]
    COMPARED.set(COMPARED.get() + 1);
    text != base
}

impl Texts {
    pub fn new(text: String, base: String) -> Texts {
        Texts { differ: differ(&text, &base), text, base }
    }

    /// A file that was just read.
    pub fn both(text: String) -> Texts {
        Texts { base: text.clone(), text, differ: false }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn differ(&self) -> bool {
        self.differ
    }

    pub fn set_text(&mut self, text: String) {
        (self.differ, self.text) = (differ(&text, &self.base), text);
    }

    pub fn set_base(&mut self, base: String) {
        (self.differ, self.base) = (differ(&self.text, &base), base);
    }
}
