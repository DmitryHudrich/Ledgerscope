use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};

const POSTGRES_URL: &str = "LEDGERSCOPE_TEST_POSTGRES_URL";
const LONGER_IDS: &str = "0027";

const OLD_ROWS: &str = "
    insert into users (id, email, name, password_hash, created_at)
        values ('00000000-0000-0000-0000-000000000001', 'old@example.com', 'Old', 'x', now());
    insert into label_marks (user_id, chain_id, address, value, main)
        values ('00000000-0000-0000-0000-000000000001', 1, decode(repeat('ab', 20), 'hex'), 'mine', true);
    insert into risk_listings (id, list, chain_id, address, name, first_seen, last_seen)
        values ('00000000-0000-0000-0000-000000000002', 'ofac', 728126428, decode(repeat('cd', 20), 'hex'), 'n', now(), now());
";

async fn rows(database: &mut PgConnection) -> Vec<String> {
    sqlx::query_scalar(
        "select m::text from label_marks m union all select l::text from risk_listings l order by 1",
    )
    .fetch_all(database)
    .await
    .unwrap()
}

async fn takes(database: &mut PgConnection, bytes: usize) -> bool {
    let mut attempt = database.begin().await.unwrap();
    sqlx::query(
        "insert into label_marks (user_id, chain_id, address, value, main)
         values ('00000000-0000-0000-0000-000000000001', 9, $1, 'x', false)",
    )
    .bind(vec![7_u8; bytes])
    .execute(&mut *attempt)
    .await
    .is_ok()
}

#[tokio::test]
async fn longer_ids_are_allowed_and_old_rows_stay_as_they_were() {
    let Ok(url) = std::env::var(POSTGRES_URL) else {
        return;
    };
    let name = format!("ledgerscope_migration_test_{}", std::process::id());
    let mut admin = PgConnection::connect(&url).await.unwrap();
    admin
        .execute(AssertSqlSafe(format!("create database {name}")))
        .await
        .unwrap();
    let mut target = reqwest::Url::parse(&url).unwrap();
    target.set_path(&name);
    let mut database = PgConnection::connect(target.as_str()).await.unwrap();

    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    let mut before = Vec::new();
    for file in files {
        let last = file
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(LONGER_IDS));
        if last {
            database.execute(OLD_ROWS).await.unwrap();
            before = rows(&mut database).await;
            assert_eq!(before.len(), 2);
            assert!(!takes(&mut database, 32).await);
        }
        let text = std::fs::read_to_string(&file).unwrap();
        sqlx::raw_sql(AssertSqlSafe(text))
            .execute(&mut database)
            .await
            .unwrap();
        if last {
            assert_eq!(rows(&mut database).await, before);
            for bytes in [20, 32, 36, 64] {
                assert!(takes(&mut database, bytes).await, "{bytes}");
            }
            for bytes in [19, 65] {
                assert!(!takes(&mut database, bytes).await, "{bytes}");
            }
        }
    }
    assert!(!before.is_empty());

    drop(database);
    admin
        .execute(AssertSqlSafe(format!("drop database {name} with (force)")))
        .await
        .unwrap();
}
