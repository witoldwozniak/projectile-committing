//! The "Pointing at the display" part: connects what Hex recorded to this window.

use pointing::{PointingHost, Record, State};
use rune::{El, Tx, Waker};

use crate::app::{App, NAME, Page};
use crate::parts::display;

pub use pointing::forget;

#[derive(Default)]
pub struct Part {
    pub state: State,
}

impl PointingHost for App {
    fn pointing(&self) -> &State {
        &self.pointing.state
    }
    fn pointing_mut(&mut self) -> &mut State {
        &mut self.pointing.state
    }
    fn waker(&self) -> Waker {
        App::waker(self)
    }
    fn shown(&self) -> &Record {
        display::record(&self.display.state)
    }
}

/// Looks for captures from now on.
pub fn connect(s: &mut App) {
    pointing::connect(s, NAME);
}

/// After the display's, which writes down what the last frame showed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    pointing::poll(s, tx)
}

/// The card above the text box, when a recording waits.
pub fn view(s: &App) -> Option<El> {
    (s.page == Page::Talk).then(|| pointing::view(s, s.here())).flatten()
}
