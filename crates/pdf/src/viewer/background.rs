//! Work away from the window's thread.

pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("the system starts a thread");
}

/// Does jobs one after the other, until `each` returns false or this is dropped.
pub struct Lane<T> {
    jobs: std::sync::mpsc::Sender<T>,
}

impl<T: Send + 'static> Lane<T> {
    pub fn new(name: &str, mut each: impl FnMut(T) -> bool + Send + 'static) -> Lane<T> {
        let (jobs, come) = std::sync::mpsc::channel();
        spawn(name, move || while come.recv().is_ok_and(&mut each) {});
        Lane { jobs }
    }

    pub fn send(&self, job: T) {
        // One that ended has nobody who waits for its answers.
        self.jobs.send(job).ok();
    }
}
