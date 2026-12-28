//! The "Duel" part in the window.

use duel::{DuelHost, State};
use host::{Beside, Host as _, Place};
use rune::Tx;
use types::{Blind, Item};

use crate::app::{App, Page};

impl DuelHost for App {
    fn duels(&self) -> &State {
        &self.duels
    }
    fn duels_mut(&mut self) -> &mut State {
        &mut self.duels
    }
    fn blind(&self) -> &Blind {
        &self.blind
    }
    fn open_duel(&mut self, duel: &str, tx: &mut Tx) {
        let item = Item::Duel { duel: duel.to_owned() };
        if self.page != Page::Talk {
            // It belongs beside the conversation in which its project is talked about.
            let records = &self.store.records;
            let project = records.get(duel).and_then(|record| record.content.project()).map(str::to_owned);
            let home = project.and_then(|project| match &records.get(&project)?.content {
                types::tracker::Content::Project(project) => Some(project.directory.clone()),
                _ => None,
            });
            let talks = home.map(|home| self.store.conversations(&home)).unwrap_or_default();
            let coordinator = talks.iter().find(|session| session.agent.as_deref() == Some("coordinator"));
            let Some(session) = coordinator.or(talks.first()).map(|session| session.id.clone()) else {
                // The project has none, and a dialog needs none.
                return self.show(item, Beside::Over, tx);
            };
            self.go(Place::Session(session), tx);
        }
        self.show(item, Beside::Tab, tx);
    }
    fn project(&self) -> Option<String> {
        (self.page != Page::Start).then(|| self.home().to_owned())
    }
}
