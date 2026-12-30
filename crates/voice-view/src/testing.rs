//! A window without a screen in which somebody talks, for the test with a real OpenCode server.

use host::{Done, Insert, Place, Stage};
use look::Look;
use rune::Tx;
use types::Update;
use types::agents::{Command, Ticket};
use voice_wire::{State, Tell};

use crate::scenes::{self, Window};

pub struct Talk {
    window: Window,
    session: String,
    /// So much of what the window wanted was given to the server.
    taken: usize,
}

impl Talk {
    /// Switches `session` to voice. `told` is what is known of it.
    pub fn new(session: &str, told: impl IntoIterator<Item = Update>) -> Talk {
        let mut window = Stage::new(scenes::Part::default(), Look::dark(), &[], Place::Session(session.to_owned()));
        told.into_iter().for_each(|update| window.hear(update));
        let mut talk = Talk { window, session: session.to_owned(), taken: 0 };
        talk.tell(scenes::setup(true));
        crate::switch(&mut talk.window, session, &mut Tx::default());
        talk.tell(Tell::State { state: State::Listening });
        talk
    }

    fn tell(&mut self, told: Tell) {
        crate::hear_voice(&mut self.window, told, &mut Tx::default());
    }

    /// The user says this. `follows`: soon after their last words.
    pub fn says(&mut self, text: &str, follows: bool) {
        let to = self.window.part.listening().expect("it listens");
        self.tell(Tell::Turn { to, text: text.to_owned(), heard: None, check: false, follows });
    }

    /// What the window wants from the server since the last time.
    pub fn commands(&mut self) -> Vec<(Ticket, Command)> {
        let all = self.window.done.iter().enumerate().skip(self.taken);
        let commands = all.filter_map(|(at, done)| match done {
            // The stage numbers what it is asked for.
            Done::Sent(command) => Some((Ticket(at as u64 + 1), command.clone())),
            _ => None,
        });
        let commands = commands.collect();
        self.taken = self.window.done.len();
        commands
    }

    pub fn hears(&mut self, update: Update) {
        self.window.hear(update.clone());
        crate::hear(&mut self.window, &update, &mut Tx::default());
    }

    /// The next frame, so many seconds later. Returns whether something that was said waits.
    pub fn frame(&mut self, seconds: f64) -> bool {
        self.window.clock += seconds;
        crate::poll(&mut self.window, &mut Tx::default())
    }

    /// What was put into the text box of the thread.
    pub fn text_box(&self) -> Vec<&str> {
        let words = |done| match done {
            &Done::Inserted(ref session, Insert::Text(ref text)) if *session == self.session => Some(&**text),
            _ => None,
        };
        self.window.done.iter().filter_map(words).collect()
    }
}
