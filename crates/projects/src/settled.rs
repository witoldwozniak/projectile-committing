//! Whether a button has been there long enough to be read. What comes, goes or changes moves the ones below it, and a click
//! that was meant for one of them must not land on another. What is above stays where it is, so that can be clicked.

use std::collections::HashMap;

use host::Place;
use look::motion;

use crate::{ProjectsHost, asks, home, notes};

#[derive(Default)]
pub struct Settled {
    /// What stood there last, from top to bottom. `None` until it was looked at.
    seen: Option<Vec<Stands>>,
    /// When each of them came to its place, on the window's clock, and when it changed there.
    moved: HashMap<String, f64>,
    changed: HashMap<String, f64>,
}

/// Something with buttons, or above them.
struct Stands {
    key: String,
    /// What makes its row look different.
    shape: (u8, bool, bool),
    /// The revision of its record.
    revision: u64,
}

impl Stands {
    fn plain(key: String) -> Stands {
        Stands { key, shape: (0, false, false), revision: 0 }
    }
}

/// Looks before each frame at what stands there.
pub fn poll<H: ProjectsHost>(s: &mut H) {
    let store = s.store();
    let mut all: Vec<Stands> = Vec::new();
    let at_home = s.place() == Place::Home;
    if at_home {
        all.extend(store.requests().iter().map(|request| Stands::plain(request.id.clone())));
        all.extend(store.used_up().iter().map(|by| Stands::plain(by.used_up.provider.clone())));
    }
    all.extend(notes::keys(s).map(|key| Stands::plain(key.to_owned())));
    if at_home {
        let waiting = asks::waiting(s).map(|(record, _)| (record, 0, true, true));
        let listed = home::listed(s);
        let listed = listed.iter().map(|row| (row.record, 1 + row.order, row.stops, row.starts));
        all.extend(waiting.chain(listed).map(|(record, order, stops, starts)| Stands {
            key: record.id.clone(),
            shape: (order, stops, starts),
            revision: record.revision,
        }));
    }
    let clock = s.clock();
    let Settled { seen, moved, changed } = &mut s.projects_mut().settled;
    if let Some(seen) = seen {
        let same = |(now, before): &(&Stands, &Stands)| now.key == before.key && now.shape == before.shape;
        let above = all.iter().zip(&*seen).take_while(same).count();
        moved.extend(all[above..].iter().map(|one| (one.key.clone(), clock)));
        let before: HashMap<&str, u64> = seen.iter().map(|one| (&*one.key, one.revision)).collect();
        let other = all.iter().filter(|one| before.get(&*one.key) != Some(&one.revision));
        changed.extend(other.map(|one| (one.key.clone(), clock)));
    }
    let here = |key: &String| all.iter().any(|one| one.key == *key);
    moved.retain(|key, _| here(key));
    changed.retain(|key, _| here(key));
    *seen = Some(all);
}

fn long_ago<H: ProjectsHost>(s: &H, since: Option<&f64>) -> bool {
    since.is_none_or(|since| s.clock() - since >= motion::TOO_SOON.as_secs_f64())
}

/// Whether the buttons of `key`, a note or a task, have stood where they are for a moment.
pub fn settled<H: ProjectsHost>(s: &H, key: &str) -> bool {
    long_ago(s, s.projects().settled.moved.get(key))
}

/// The same, and what the task says has been there as long. For a button that agrees to it.
pub fn read<H: ProjectsHost>(s: &H, key: &str) -> bool {
    settled(s, key) && long_ago(s, s.projects().settled.changed.get(key))
}
