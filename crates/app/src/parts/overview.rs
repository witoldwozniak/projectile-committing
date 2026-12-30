//! The "Overview assistant" part: what stands under "Overview" on the start screen. All of it is in the crate `overview`.

use overview::{OverviewHost, PART, State};
use rune::El;
use serde_json::{Map, Value};

pub use overview::{action, by_itself, hear, hear_tracker, poll, shows_itself, sum_up_by_itself, view};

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
    fn project_icon(&self, home: &str, side: f32) -> El {
        ::projects::icon(self, home, side)
    }
    fn change_overview(&mut self, change: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String> {
        self.kept.take(PART, change)
    }
}
