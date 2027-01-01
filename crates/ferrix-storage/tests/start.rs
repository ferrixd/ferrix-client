//! Alone in its program: only the first connections of all can go wrong here.

use std::sync::Barrier;
use std::thread;

use ferrix_storage::Store;

#[test]
fn many_threads_can_open_the_first_databases() {
    let barrier = Barrier::new(16);
    thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                barrier.wait();
                Store::in_memory().unwrap();
            });
        }
    });
}
