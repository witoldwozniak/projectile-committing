//! Something that comes piece by piece from another program or the network, which can stop saying anything. It comes on a
//! thread of its own, so whoever waits for it can stop at any moment.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

/// How soon it is noticed that nobody wants more.
const LOOKS: Duration = Duration::from_millis(50);

pub enum Ended {
    /// All of it came.
    Complete,
    /// Nobody wanted more.
    Unwanted,
    /// Nothing came for as long as was allowed.
    Silent,
}

/// Gives every piece that `source` sends to `take`, which says whether more is wanted. It is also asked without a piece,
/// again and again. `source` learns from its sender when that has ended, and stops by itself then.
pub fn receive<T: Send + 'static>(
    patience: Duration,
    source: impl FnOnce(&dyn Fn(T) -> bool) -> Result<(), String> + Send + 'static,
    take: &mut dyn FnMut(Option<T>) -> Result<bool, String>,
) -> Result<Ended, String> {
    let (send, pieces): (_, Receiver<Result<Option<T>, String>>) = sync_channel(8);
    thread::spawn(move || {
        let ended = source(&|piece| send.send(Ok(Some(piece))).is_ok());
        send.send(ended.map(|()| None)).ok();
    });
    let mut last = Instant::now();
    loop {
        let piece = match pieces.recv_timeout(LOOKS) {
            Ok(piece) => {
                last = Instant::now();
                let Some(piece) = piece? else { return Ok(Ended::Complete) };
                Some(piece)
            }
            Err(RecvTimeoutError::Disconnected) => return Err("it broke off".into()),
            Err(RecvTimeoutError::Timeout) if last.elapsed() > patience => return Ok(Ended::Silent),
            Err(RecvTimeoutError::Timeout) => None,
        };
        if !take(piece)? {
            return Ok(Ended::Unwanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_when_all_came_when_nobody_wants_more_and_when_nothing_comes() {
        let patience = Duration::from_millis(300);
        // The source says 1, 2, 3, and then it is done, hangs or fails.
        for (then, wants, expected) in
            [("done", 9, "complete"), ("hang", 9, "silent"), ("hang", 2, "unwanted"), ("fail", 9, "broken")]
        {
            let source = move |send: &dyn Fn(u32) -> bool| {
                (1..=3).all(|number| send(number));
                match then {
                    "hang" => thread::sleep(Duration::from_secs(60)),
                    "fail" => return Err("broken".to_owned()),
                    _ => {}
                }
                Ok(())
            };
            let begin = Instant::now();
            let mut got = 0;
            let ended = receive(patience, source, &mut |piece| {
                got = piece.unwrap_or(got);
                Ok(got < wants)
            });
            let ended = match ended {
                Ok(Ended::Complete) => "complete".to_owned(),
                Ok(Ended::Silent) => "silent".to_owned(),
                Ok(Ended::Unwanted) => "unwanted".to_owned(),
                Err(why) => why,
            };
            assert_eq!((ended.as_str(), got), (expected, wants.min(3)), "{then}");
            assert!(begin.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn what_hangs_from_the_beginning_can_be_stopped() {
        let begin = Instant::now();
        let source = |_: &dyn Fn(()) -> bool| {
            thread::sleep(Duration::from_secs(60));
            Ok(())
        };
        let ended = receive(Duration::from_secs(60), source, &mut |_| Ok(begin.elapsed() < Duration::from_millis(100)));
        assert!(matches!(ended, Ok(Ended::Unwanted)) && begin.elapsed() < Duration::from_secs(5));
    }
}
