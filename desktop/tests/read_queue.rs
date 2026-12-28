//! L'ordre des lectures : quatre à la fois, et seulement ce qui sert encore.

use easyactions_desktop::screens::repositories::read_queue::ReadQueue;

type Queue = ReadQueue<u32, ()>;

const NOTHING: [u32; 0] = [];

/// Fait partir tout ce qui peut partir, et le rend dans l'ordre.
fn start_all(queue: &mut Queue) -> Vec<u32> {
    let mut started = Vec::new();
    while let Some(key) = queue.take_next() {
        queue.start(key, ());
        started.push(key);
    }
    started
}

#[test]
fn quatre_lectures_a_la_fois_dans_l_ordre_demande() {
    let mut queue = Queue::default();
    queue.want(1..=7);
    assert_eq!(start_all(&mut queue), [1, 2, 3, 4]);
    assert_eq!(start_all(&mut queue), NOTHING);
    queue.finish(&3);
    assert_eq!(start_all(&mut queue), [5]);
    queue.finish(&1);
    queue.finish(&5);
    assert_eq!(start_all(&mut queue), [6, 7]);
    queue.finish(&2);
    assert_eq!(start_all(&mut queue), NOTHING);
}

#[test]
fn ce_qui_n_est_plus_demande_quitte_la_file() {
    let mut queue = Queue::default();
    queue.want(1..=7);
    start_all(&mut queue);
    queue.want([20, 21]);
    for finished in 1..=4 {
        queue.finish(&finished);
    }
    assert_eq!(start_all(&mut queue), [20, 21]);
}

#[test]
fn une_lecture_en_cours_n_est_pas_lancee_une_seconde_fois() {
    let mut queue = Queue::default();
    queue.want([1, 2]);
    start_all(&mut queue);
    queue.want([2, 1, 3, 3]);
    assert_eq!(start_all(&mut queue), [3], "nor asked twice at once");
    queue.finish(&1);
    queue.want([1]);
    assert_eq!(start_all(&mut queue), [1], "finished, it can be read again");
}
