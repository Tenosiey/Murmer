use murmer_server::db;

#[tokio::test]
async fn first_key_claims_a_name_until_unbound() {
    let db = db::init(":memory:").await.expect("in-memory db");

    assert_eq!(db::get_user_key(&db, "alice").await.expect("lookup"), None);

    db::bind_user_key(&db, "alice", "key-a")
        .await
        .expect("bind");
    assert_eq!(
        db::get_user_key(&db, "alice").await.expect("lookup"),
        Some("key-a".to_string())
    );

    // A later claim with a different key must not overwrite the binding.
    db::bind_user_key(&db, "alice", "key-b")
        .await
        .expect("rebind attempt");
    assert_eq!(
        db::get_user_key(&db, "alice").await.expect("lookup"),
        Some("key-a".to_string())
    );

    // Unbinding releases the name for a new key.
    assert!(db::unbind_user_name(&db, "alice").await.expect("unbind"));
    assert!(
        !db::unbind_user_name(&db, "alice")
            .await
            .expect("second unbind")
    );
    db::bind_user_key(&db, "alice", "key-b")
        .await
        .expect("bind new key");
    assert_eq!(
        db::get_user_key(&db, "alice").await.expect("lookup"),
        Some("key-b".to_string())
    );
}

/// The bound bundle's ML-DSA key gates every later login, so a second
/// bundle must not replace it: that would let whoever breaks the Ed25519 key
/// bind an ML-DSA key of their own. Unbinding the name releases it too.
#[tokio::test]
async fn the_first_post_quantum_bundle_stays_bound() {
    let db = db::init(":memory:").await.expect("in-memory db");
    db::bind_user_key(&db, "alice", "key-a")
        .await
        .expect("bind");
    assert_eq!(
        db::get_user_pq_keys(&db, "alice").await.expect("read"),
        None
    );

    db::set_user_pq_keys(&db, "alice", "first")
        .await
        .expect("set");
    db::set_user_pq_keys(&db, "alice", "second")
        .await
        .expect("set");
    assert_eq!(
        db::get_user_pq_keys(&db, "alice").await.expect("read"),
        Some("first".to_string())
    );

    db::unbind_user_name(&db, "alice").await.expect("unbind");
    db::bind_user_key(&db, "alice", "key-b")
        .await
        .expect("rebind");
    assert_eq!(
        db::get_user_pq_keys(&db, "alice").await.expect("read"),
        None
    );
}
