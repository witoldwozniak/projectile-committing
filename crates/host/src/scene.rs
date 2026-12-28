use look::Look;
use rune::{AppSpec, Cx, El};

/// A picture for the gallery: a part of the window drawn from recorded data. The gallery runs one by its name.
pub struct Scene {
    /// Its name in the gallery: the part, a slash, and what it shows.
    pub name: &'static str,
    /// What there is to look at, in a sentence.
    pub about: &'static str,
    run: Box<dyn Fn(Look)>,
}

impl Scene {
    /// `make` makes the state that `view` draws, in the look it is given.
    pub fn new<S: 'static>(
        name: &'static str,
        about: &'static str,
        size: (f32, f32),
        make: fn(Look) -> S,
        view: fn(&S, &mut Cx<S>) -> El,
    ) -> Scene {
        let run = move |look: Look| {
            let spec = AppSpec {
                fonts: look::FONTS,
                families: look::FAMILIES,
                ..AppSpec::new(name, size, || unreachable!("the state is made below"), view)
            };
            spec.with_state(make(look)).run();
        };
        Scene { name, about, run: Box::new(run) }
    }

    /// Opens the scene, or draws it to a file when Rune's flags ask for that.
    pub fn run(&self, look: Look) {
        (self.run)(look);
    }
}
