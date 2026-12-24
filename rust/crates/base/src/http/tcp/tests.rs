use super::*;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::net::TcpListener;

fn address(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

/// A connector that hangs, fails or succeeds by the last part of the address: .1 hangs, .2 is refused, others connect.
async fn fake(at: SocketAddr, tried: Arc<Mutex<Vec<SocketAddr>>>) -> io::Result<SocketAddr> {
    tried.lock().unwrap().push(at);
    match at.ip().to_string().rsplit(['.', ':']).next() {
        Some("1") => std::future::pending().await,
        Some("2") => Err(io::Error::from_raw_os_error(libc::ECONNREFUSED)),
        _ => Ok(at),
    }
}

async fn attempt(list: &[&str], wait: u64) -> (io::Result<SocketAddr>, Vec<SocketAddr>) {
    let tried = Arc::new(Mutex::new(Vec::new()));
    let addresses = list.iter().map(|a| address(a)).collect();
    let seen = tried.clone();
    let got = in_turn(addresses, Duration::from_millis(wait), move |at| fake(at, seen.clone())).await;
    let tried = tried.lock().unwrap().clone();
    (got, tried)
}

#[test]
fn the_families_take_turns_beginning_with_the_first_and_each_address_once() {
    let list = [
        "[::1]:1",
        "[::2]:1",
        "[::2]:1",
        "10.0.0.1:1",
        "10.0.0.2:1",
        "10.0.0.3:1",
    ]
    .map(address);
    let order = ["[::1]:1", "10.0.0.1:1", "[::2]:1", "10.0.0.2:1", "10.0.0.3:1"].map(address);
    assert_eq!(in_order(list.to_vec()), order);
    let list = ["10.0.0.1:1", "[::1]:1", "[::2]:1"].map(address);
    assert_eq!(
        in_order(list.to_vec()),
        ["10.0.0.1:1", "[::1]:1", "[::2]:1"].map(address)
    );
    assert!(in_order(Vec::new()).is_empty());
}

#[tokio::test]
async fn an_address_that_does_not_answer_is_given_up_after_the_wait() {
    let started = Instant::now();
    let (got, tried) = attempt(&["192.0.2.1:9", "192.0.2.7:9"], 250).await;
    assert_eq!(got.unwrap(), address("192.0.2.7:9"));
    assert_eq!(tried.len(), 2);
    assert!(started.elapsed() >= Duration::from_millis(250));
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[tokio::test]
async fn a_refusal_goes_on_at_once_and_the_first_error_is_given() {
    let started = Instant::now();
    let (got, tried) = attempt(&["192.0.2.2:9", "192.0.2.7:9"], 60_000).await;
    assert_eq!(got.unwrap(), address("192.0.2.7:9"));
    assert_eq!(tried.len(), 2);
    assert!(started.elapsed() < Duration::from_secs(30));
    let (got, _) = attempt(&["192.0.2.2:9", "192.0.2.12:9"], 60_000).await;
    assert_eq!(got.unwrap(), address("192.0.2.12:9"));
}

#[tokio::test]
async fn the_last_address_is_waited_for_as_long_as_the_caller_waits() {
    let run = attempt(&["192.0.2.2:9", "192.0.2.1:9"], 20);
    assert!(tokio::time::timeout(Duration::from_millis(200), run).await.is_err());
    let (got, _) = attempt(&["192.0.2.2:9"], 20).await;
    assert_eq!(got.unwrap_err().raw_os_error(), Some(libc::ECONNREFUSED));
}

#[tokio::test]
async fn a_name_whose_first_address_is_dead_is_reached_through_the_next() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let live = listener.local_addr().unwrap();
    // The first address is of a block that is nowhere: it hangs or is refused, and both go on to the next.
    let resolve = async move { Ok(vec![address("192.0.2.1:9"), live]) };
    let stream = tokio::time::timeout(Duration::from_secs(10), connect_resolved(resolve))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stream.peer_addr().unwrap(), live);
    let none = connect_resolved(async { Ok(Vec::new()) }).await;
    assert!(none.is_err());
    assert!(connect_tcp("127.0.0.1", live.port()).await.is_ok());
    assert!(connect_tcp("name.invalid", 1).await.is_err());
}

// Review: the doctor must still be able to say that a name was not found or that a connection timed out.
#[tokio::test]
async fn a_failed_connection_has_the_code_that_node_gives_it() {
    let unknown = connect_tcp("name.invalid", 1).await.unwrap_err();
    assert!(
        matches!(code_of(&unknown), Some("ENOTFOUND" | "EAI_AGAIN")),
        "{unknown:?}"
    );
    let (got, _) = attempt(&["192.0.2.1:9", "192.0.2.2:9"], 20).await;
    let given_up = got.unwrap_err();
    assert_eq!(code_of(&given_up), Some("ETIMEDOUT"), "{given_up:?}");
    assert_eq!(given_up.kind(), io::ErrorKind::TimedOut);
    let (got, _) = attempt(&["192.0.2.2:9"], 20).await;
    assert_eq!(code_of(&got.unwrap_err()), Some("ECONNREFUSED"));
    let none = connect_resolved(async { Ok(Vec::new()) }).await.unwrap_err();
    assert_eq!(code_of(&none), Some("ENOTFOUND"));
}

// The words of a failed lookup are those of the C library: glibc and macOS say one thing, musl another.
#[test]
fn a_lookup_to_try_again_is_known_by_the_words_of_each_library() {
    let code = |words: &str| lookup_code(&format!("failed to lookup address information: {words}"));
    assert_eq!(code("Temporary failure in name resolution"), "EAI_AGAIN");
    assert_eq!(code("Try again"), "EAI_AGAIN");
    assert_eq!(code("Name or service not known"), "ENOTFOUND");
    assert_eq!(code("Name does not resolve"), "ENOTFOUND");
}
