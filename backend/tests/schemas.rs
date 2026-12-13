//! Each environment lives in its own Postgres schema: `dev` and `prod` get
//! their own tables, migration history and change notifications, even in one
//! database, and nothing lands in `public`.

use sqlx::{PgPool, postgres::PgListener};
use tradstry::{db, realtime};

async fn tables(pool: &PgPool, schema: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = $1 ORDER BY 1",
    )
    .bind(schema)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn dev_and_prod_get_their_own_tables_and_channels(pool: PgPool) {
    let options = pool.connect_options().as_ref().clone();
    let dev = db::connect_with(options.clone(), "dev").await.unwrap();
    let prod = db::connect_with(options, "prod").await.unwrap();

    let dev_tables = tables(&pool, "dev").await;
    assert!(
        dev_tables.contains(&"trades".to_owned())
            && dev_tables.contains(&"_sqlx_migrations".to_owned())
    );
    assert_eq!(
        dev_tables,
        tables(&pool, "prod").await,
        "both schemas are fully migrated"
    );
    assert!(
        tables(&pool, "public").await.is_empty(),
        "nothing is created in public"
    );

    let mut dev_events = PgListener::connect_with(&pool).await.unwrap();
    dev_events.listen(&realtime::channel("dev")).await.unwrap();
    sqlx::query("INSERT INTO users (id, stytch_user_id) VALUES ($1, 'user-dev')")
        .bind(db::new_id())
        .execute(&dev)
        .await
        .unwrap();
    let user: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users")
        .fetch_one(&dev)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces (id, user_id, name) VALUES ($1, $2, 'Dev')")
        .bind(db::new_id())
        .bind(user)
        .execute(&dev)
        .await
        .unwrap();
    let notification = tokio::time::timeout(std::time::Duration::from_secs(5), dev_events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(
        notification.payload().contains("\"workspaces\""),
        "{}",
        notification.payload()
    );

    let in_prod: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&prod)
        .await
        .unwrap();
    assert_eq!(in_prod, 0, "dev's rows are not visible from prod");
}
#[sqlx::test(migrations = false)]
async fn variation_upgrade_preserves_existing_journal_values(pool: PgPool) {
    use serde_json::{Value, json};
    for migration in db::MIGRATOR.iter().filter(|m| m.version < 5) {
        sqlx::raw_sql(migration.sql.clone())
            .execute(&pool)
            .await
            .unwrap();
    }
    let user = db::new_id();
    let w = db::new_id();
    let book = db::new_id();
    let label = db::new_id();
    let note = db::new_id();
    sqlx::query("INSERT INTO users(id,stytch_user_id) VALUES($1,'upgrade-owner')")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces(id,user_id,name) VALUES($1,$2,'Paper')")
        .bind(w)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO journal_labels(id,user_id,kind,name) VALUES($1,$2,'edge','Volume')")
        .bind(label)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let rules = json!([{"id":db::new_id(),"text":"Original rule"}]);
    let rich: Value = serde_json::from_str(include_str!("fixtures/rich_trade_note.json")).unwrap();
    sqlx::query("INSERT INTO playbooks(id,user_id,name,entry_rules,exit_rules,notes) VALUES($1,$2,'Range',$3,'[]',$4)")
        .bind(book).bind(user).bind(&rules).bind(&rich).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO playbook_labels(user_id,playbook_id,label_id,kind) VALUES($1,$2,$3,'edge')",
    )
    .bind(user)
    .bind(book)
    .bind(label)
    .execute(&pool)
    .await
    .unwrap();
    let snapshot = json!({"id":book,"name":"Range","version":1,"archived":false,"entry_rules":rules,"exit_rules":[],"edges":[],"entry_tactics":[],"notes":rich});
    sqlx::query("INSERT INTO trade_annotations(id,user_id,workspace_id,trade_id,anchor_fill_key,notes,record_version,rule_adherence,playbook_id,playbook_snapshot,playbook_answers) VALUES($1,$2,$3,'old-trade','old-fill',$4,7,4,$5,$6,'{}')")
        .bind(note).bind(user).bind(w).bind(&rich).bind(book).bind(snapshot).execute(&pool).await.unwrap();
    let before: Value = sqlx::query_scalar("SELECT to_jsonb(a) FROM trade_annotations a")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../migrations/0005_playbook_variations.sql"))
        .execute(&pool)
        .await
        .unwrap();
    let after:Value=sqlx::query_scalar("SELECT to_jsonb(a)-'playbook_variation_id'-'playbook_added_labels' FROM trade_annotations a").fetch_one(&pool).await.unwrap();
    assert_eq!(
        before, after,
        "upgrade must preserve note, rating, review and version exactly"
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM playbook_labels")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM playbook_variations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "no invented historical variation");
}

#[sqlx::test(migrations = false)]
async fn hierarchy_upgrade_preserves_history_and_blocks_incomplete_older_writes(pool: PgPool) {
    use serde_json::{Value, json};
    for migration in db::MIGRATOR.iter().filter(|m| m.version < 6) {
        sqlx::raw_sql(migration.sql.clone())
            .execute(&pool)
            .await
            .unwrap();
    }
    let user = db::new_id();
    let workspace = db::new_id();
    let book = db::new_id();
    let annotation = db::new_id();
    let edge = db::new_id();
    let label = db::new_id();
    sqlx::query("INSERT INTO users(id,stytch_user_id) VALUES($1,'hierarchy-upgrade')")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces(id,user_id,name) VALUES($1,$2,'Paper')")
        .bind(workspace)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO journal_labels(id,user_id,kind,name) VALUES($1,$2,'edge','High Volume')",
    )
    .bind(label)
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    let rules = json!([{"id":db::new_id(),"text":"Original rule"}]);
    let notes: Value = serde_json::from_str(include_str!("fixtures/rich_trade_note.json")).unwrap();
    sqlx::query("INSERT INTO playbooks(id,user_id,name,entry_rules,exit_rules,notes) VALUES($1,$2,'Original',$3,'[]',$4)")
        .bind(book).bind(user).bind(&rules).bind(&notes).execute(&pool).await.unwrap();
    let snapshot = json!({"id":book,"name":"Original","version":1,"archived":false,"entry_rules":rules,"exit_rules":[],"edges":[],"entry_tactics":[],"notes":notes,"format_version":2});
    sqlx::query("INSERT INTO trade_annotations(id,user_id,workspace_id,trade_id,anchor_fill_key,notes,record_version,rule_adherence,playbook_id,playbook_snapshot,playbook_answers) VALUES($1,$2,$3,'old-trade','old-fill',$4,7,4,$5,$6,'{}')")
        .bind(annotation).bind(user).bind(workspace).bind(&notes).bind(book).bind(&snapshot).execute(&pool).await.unwrap();
    let before: Value = sqlx::query_scalar("SELECT to_jsonb(a) FROM trade_annotations a")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../migrations/0006_playbook_hierarchy.sql"))
        .execute(&pool)
        .await
        .unwrap();
    let after: Value =
        sqlx::query_scalar("SELECT to_jsonb(a)-'playbook_selection' FROM trade_annotations a")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        before, after,
        "the upgrade must not change stored reviews, notes, ratings or versions"
    );
    sqlx::query("INSERT INTO playbook_edges(id,user_id,playbook_id,label_id,position,entry_rules) VALUES($1,$2,$3,$4,0,$5)")
        .bind(edge).bind(user).bind(book).bind(label).bind(&rules).execute(&pool).await.unwrap();
    let mut incomplete = snapshot.clone();
    incomplete["version"] = json!(2);
    assert!(
        sqlx::query("UPDATE trade_annotations SET playbook_snapshot=$2 WHERE id=$1")
            .bind(annotation)
            .bind(&incomplete)
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query(
            "INSERT INTO playbook_labels(user_id,playbook_id,label_id,kind) VALUES($1,$2,$3,'edge')"
        )
        .bind(user)
        .bind(book)
        .bind(label)
        .execute(&pool)
        .await
        .is_err()
    );
    sqlx::query("UPDATE trade_annotations SET initial_stop=95 WHERE id=$1")
        .bind(annotation)
        .execute(&pool)
        .await
        .unwrap();
    let unchanged: Value =
        sqlx::query_scalar("SELECT playbook_snapshot FROM trade_annotations WHERE id=$1")
            .bind(annotation)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        unchanged, snapshot,
        "unrelated edits retain the historical checklist"
    );
    let selected = json!([{"edge_id":edge,"tactic_ids":[]}]);
    let mut complete = snapshot.clone();
    complete["format_version"] = json!(3);
    complete["selections"] = selected.clone();
    sqlx::query(
        "UPDATE trade_annotations SET playbook_snapshot=$2,playbook_selection=$3 WHERE id=$1",
    )
    .bind(annotation)
    .bind(&complete)
    .bind(&selected)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE trade_annotations SET notes=$2 WHERE id=$1")
        .bind(annotation)
        .bind(notes)
        .execute(&pool)
        .await
        .unwrap();
    let unchanged: Value =
        sqlx::query_scalar("SELECT playbook_snapshot FROM trade_annotations WHERE id=$1")
            .bind(annotation)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unchanged, complete);
}
