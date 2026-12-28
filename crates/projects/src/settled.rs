//! Whether what can be clicked has been there long enough to be read. What comes, goes or changes moves the buttons below
//! it, and a click that was meant for one of them must not land on another.

use types::tracker::Content;

use crate::{ProjectsHost, asks, notes};

/// In seconds. The part "Approvals and questions" waits as long.
const TOO_SOON: f64 = 0.4;

#[derive(Default)]
pub struct Settled {
    /// What stood there last. `None` until it was looked at.
    seen: Option<Vec<String>>,
    /// When that changed, on the window's clock.
    since: Option<f64>,
}

/// Looks before each frame at what waits for a click.
pub fn poll<H: ProjectsHost>(s: &mut H) {
    let store = s.store();
    let mut all: Vec<String> = notes::keys(s).map(str::to_owned).collect();
    all.extend(store.requests().iter().map(|request| request.id.clone()));
    all.extend(store.used_up().iter().map(|by| by.used_up.provider.clone()));
    all.extend(store.records.iter().filter_map(|record| match &record.content {
        Content::Task(task) if asks::can_start(s, record, task) => Some(format!("{} {}", record.id, record.revision)),
        _ => None,
    }));
    let clock = s.clock();
    let settled = &mut s.projects_mut().settled;
    if settled.seen.as_ref() != Some(&all) {
        settled.since = settled.seen.is_some().then_some(clock);
        settled.seen = Some(all);
    }
}

pub fn settled<H: ProjectsHost>(s: &H) -> bool {
    s.projects().settled.since.is_none_or(|since| s.clock() - since >= TOO_SOON)
}
