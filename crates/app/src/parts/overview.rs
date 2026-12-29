//! The "Overview assistant" part: what stands under "Overview" on the start screen. All of it is in the crate `overview`.

use overview::{OverviewHost, PART, State};
use serde_json::{Map, Value};

pub use overview::{hear, hear_tracker, poll, shows_itself, view};

use crate::app::App;

impl OverviewHost for App {
    fn overview(&self) -> &State {
        &self.overview
    }
    fn overview_mut(&mut self) -> &mut State {
        &mut self.overview
    }
    fn in_front(&self) -> bool {
        self.focused
    }
    fn change_overview(&mut self, change: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String> {
        self.kept.take(PART, change)
    }
}
