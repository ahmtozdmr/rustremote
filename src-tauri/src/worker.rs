//! A connection that lives on a thread of its own. Some of Windows belongs to
//! the thread that made it, such as the login a thread acts with, and its
//! functions may take many seconds to answer.

use std::sync::mpsc;

use tokio::sync::oneshot;

use crate::error::{AppError, AppResult};

type Job<C> = Box<dyn FnOnce(&mut C) + Send>;

/// Way to a `C` on its thread. When it is dropped, the job at hand is finished
/// and then the `C` is dropped there.
pub struct Worker<C> {
    jobs: mpsc::Sender<Job<C>>,
}

impl<C: 'static> Worker<C> {
    /// Start a thread and make the connection on it.
    pub async fn start<E: Send + 'static>(
        open: impl FnOnce() -> Result<C, E> + Send + 'static,
    ) -> AppResult<Result<Self, E>> {
        let (jobs, todo) = mpsc::channel::<Job<C>>();
        let (opened, answer) = oneshot::channel();
        std::thread::Builder::new()
            .name("server".into())
            .spawn(move || {
                let mut connection = match open() {
                    Ok(connection) => connection,
                    Err(err) => return drop(opened.send(Err(err))),
                };
                if opened.send(Ok(())).is_ok() {
                    while let Ok(job) = todo.recv() {
                        job(&mut connection);
                    }
                }
            })
            .map_err(|err| AppError::Io(err.to_string()))?;
        let opened = answer.await.map_err(|_| AppError::Join)?;
        Ok(opened.map(|()| Self { jobs }))
    }

    /// Do something with the connection, after what was asked before. It is done
    /// even if nobody waits for the answer any more.
    pub async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut C) -> T + Send + 'static,
    ) -> AppResult<T> {
        let (done, answer) = oneshot::channel();
        let job: Job<C> = Box::new(move |connection| drop(done.send(job(connection))));
        self.jobs.send(job).map_err(|_| AppError::Join)?;
        answer.await.map_err(|_| AppError::Join)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    /// Not `Send`, like the handles of Windows.
    struct Connection(std::rc::Rc<u32>, Arc<AtomicBool>);

    impl Drop for Connection {
        fn drop(&mut self) {
            self.1.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn jobs_are_done_in_their_order_and_the_last_one_is_finished() {
        let (gone, done) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let flag = gone.clone();
        let worker = Worker::start(move || Ok::<_, ()>(Connection(7.into(), flag)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(worker.run(|c| *c.0).await.unwrap(), 7);
        let flag = done.clone();
        let job = worker.run(move |_| {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::SeqCst);
        });
        // The window is closed while something is done.
        assert!(tokio::time::timeout(Duration::from_millis(10), job)
            .await
            .is_err());
        drop(worker);
        for _ in 0..100 {
            if gone.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(gone.load(Ordering::SeqCst) && done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_connection_that_fails_says_so() {
        let worker = Worker::<u8>::start(|| Err(5)).await.unwrap();
        assert_eq!(worker.err(), Some(5));
    }
}
