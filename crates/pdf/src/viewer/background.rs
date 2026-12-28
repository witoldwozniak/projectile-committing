//! Work away from the window's thread: threads on a computer. A browser has none, so there Rune does it between frames.

use reader_core::PageRenderer;

#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("the system starts a thread");
}

#[cfg(target_arch = "wasm32")]
pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    rune::task::spawn(name, work).expect("Rune takes a task");
}

/// Does jobs one after the other, until `each` returns false or this is dropped.
pub struct Lane<T> {
    #[cfg(not(target_arch = "wasm32"))]
    jobs: std::sync::mpsc::Sender<T>,
    #[cfg(target_arch = "wasm32")]
    each: std::sync::Arc<std::sync::Mutex<Each<T>>>,
}

#[cfg(target_arch = "wasm32")]
type Each<T> = Box<dyn FnMut(T) -> bool + Send>;

impl<T: Send + 'static> Lane<T> {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(name: &str, mut each: impl FnMut(T) -> bool + Send + 'static) -> Lane<T> {
        let (jobs, come) = std::sync::mpsc::channel();
        spawn(name, move || while come.recv().is_ok_and(&mut each) {});
        Lane { jobs }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new(_: &str, each: impl FnMut(T) -> bool + Send + 'static) -> Lane<T> {
        Lane { each: std::sync::Arc::new(std::sync::Mutex::new(Box::new(each))) }
    }

    pub fn send(&self, job: T) {
        // One that ended has nobody who waits for its answers.
        #[cfg(not(target_arch = "wasm32"))]
        self.jobs.send(job).ok();
        #[cfg(target_arch = "wasm32")]
        {
            let each = self.each.clone();
            spawn("pdf-lane", move || {
                // What comes after the end only finds nobody who listens.
                let _ = each.lock().expect("a browser has one thread")(job);
            });
        }
    }
}

pub fn page_renderer(budget: usize) -> PageRenderer {
    let renderer = PageRenderer::new(0, budget);
    #[cfg(target_arch = "wasm32")]
    super::schedule_tiles(&renderer);
    renderer
}
