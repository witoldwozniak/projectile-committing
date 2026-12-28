use super::*;
use host::Stage;
use look::Look;
use rune::Cx;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};

type Window = Stage<State>;

impl ProjectsHost for Window {
    fn projects(&self) -> &State {
        &self.part
    }
    fn projects_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    vec![
        Scene::new("projects/window", "The strip, the channels and the columns", (1600.0, 900.0), project, draw),
        Scene::new("projects/home", "The start screen with every place filled", (1200.0, 900.0), start, draw),
    ]
}

fn project(look: Look) -> Window {
    let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let mut stage = Stage::new(State::default(), look, &recordings::lighthouse(), place);
    stage.store.arrange(&[]);
    stage
}

fn start(look: Look) -> Window {
    let mut stage = Stage { place: Place::Home, ..project(look) };
    stage.hear(Update::Asked(recordings::approval()));
    stage
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let empty = |words: &str| {
        let words = rune::text(words.to_owned()).font(text::BODY).color(s.look.muted);
        col().w_full().center().padding(space::L).child(words)
    };
    let columns = Columns { chat: empty("The chat"), display: empty("The display") };
    let places = Places {
        overview: Some(empty("The overview of all projects")),
        tasks: Some(empty("The tasks that run")),
        timeline: Some(empty("What all agents did")),
        reports: Some(empty("The last report of each project")),
        bookmarks: Some(empty("Bookmarks")),
        reminders: Some(empty("Reminders")),
    };
    window(s, columns, places)
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::Done;

    #[test]
    fn a_channel_opens_its_conversation() {
        let mut drawn = host::draw(project(Look::dark()), (1600.0, 900.0), draw);
        let root = drawn.state.store.threads(LIGHTHOUSE_COORDINATOR)[0].id.clone();
        host::click(&mut drawn, &format!("channel-{root}"));
        assert_eq!(drawn.state.done, [Done::Went(Place::Session(root))]);
    }

    #[test]
    fn every_place_on_the_start_screen_is_drawn_and_an_empty_one_is_not() {
        let mut drawn = host::draw(start(Look::dark()), (1200.0, 900.0), draw);
        let words = host::words(&mut drawn);
        for title in ["Waits for you", "Overview", "Tasks", "Reports", "Bookmarks", "Reminders"] {
            assert!(words.contains(title), "{title} is missing from:\n{words}");
        }
        assert!(Places::default().filled().is_empty());
    }
}
