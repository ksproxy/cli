//! The kinds of this part as the program holds them: from outside the crate, each in an `Arc<dyn Kind>`.

use ksp_base::traits::Kind;
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use std::sync::Arc;

#[test]
fn each_kind_can_be_held_as_a_kind() {
    let kinds: [Arc<dyn Kind>; 3] = [Arc::new(Http), Arc::new(ELASTICSEARCH), Arc::new(RABBITMQ)];
    let keys: Vec<&str> = kinds.iter().map(|kind| kind.names().key).collect();
    assert_eq!(keys, ["http", "elasticsearch", "rabbitmq"]);
}
