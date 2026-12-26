//! A short load check against a release build:
//! `cargo test --release -p neutrafi-sync --test load -- --ignored --nocapture`

mod common;

use std::time::{Duration, Instant};

use common::{doc, Computer, Server};
use reqwest::{Method, StatusCode};

const COMPUTERS: u32 = 50;
const TIME: Duration = Duration::from_secs(20);

/// The time of each request of a computer that asks for the list and saves a
/// document in turns, with `pause` between two requests.
async fn work(computer: Computer, pause: Duration, until: Instant) -> Vec<Duration> {
    let mut times = Vec::new();
    let mut version = 1;
    while Instant::now() < until {
        let started = Instant::now();
        let answer = if times.len() % 2 == 0 {
            computer.send(Method::GET, "/v1/docs").await
        } else {
            version += 1;
            computer
                .write(
                    &doc(version % 40),
                    u64::from(version / 40) + 1,
                    vec![7; 20_000],
                )
                .await
        };
        assert!(answer.status().is_success(), "{}", answer.status());
        answer.bytes().await.expect("body");
        times.push(started.elapsed());
        tokio::time::sleep(pause).await;
    }
    times
}

async fn measure(name: &str, pause: Duration) {
    let server = Server::with(|mut settings| {
        settings.requests_per_minute = u32::MAX;
        settings.max_bytes = 1024 * 1024 * 1024;
        settings
    })
    .await;
    let mut computers = Vec::new();
    for number in 0..COMPUTERS {
        computers.push(server.ready(&format!("person-{number}")).await);
    }
    let until = Instant::now() + TIME;
    let tasks: Vec<_> = computers
        .into_iter()
        .map(|computer| tokio::spawn(work(computer, pause, until)))
        .collect();
    let mut times = Vec::new();
    for task in tasks {
        times.extend(task.await.expect("no failed request"));
    }
    times.sort_unstable();
    let at = |part: usize| times[(times.len() - 1) * part / 100];
    println!(
        "{name}: {} requests, {} a second, median {:?}, 99 % below {:?}, slowest {:?}",
        times.len(),
        times.len() as u64 / TIME.as_secs(),
        at(50),
        at(99),
        at(100),
    );
    assert_eq!(server.get("/healthz").await.status(), StatusCode::OK);
}

#[ignore = "takes 40 seconds and only means something in a release build"]
#[tokio::test(flavor = "multi_thread")]
async fn fifty_computers_poll_and_write() {
    // 300 requests a minute, the most that a computer may send.
    measure("at the limit of each computer", Duration::from_millis(200)).await;
    measure("as fast as they can", Duration::ZERO).await;
}
