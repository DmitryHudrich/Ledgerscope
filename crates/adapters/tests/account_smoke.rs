use std::sync::Arc;

use adapters::account::{Argon2Hasher, PgAccounts, RandomTokens};
use application::{
    account::{
        AccountError, AuthService, CanvasPatch, CanvasService, KEPT_AUTOSAVES, LabelChange,
        LabelService, NewCanvas, NewLabel, OpenAt, Opened, RpcHeader, RpcNodeProbe, RpcNodeService,
        TeamService,
    },
    registry::{Actor, Gate, ScopeInput},
};
use domain::{
    account::{
        CanvasAccess, CanvasOpening, LabelAccess, Owner, ShareAccess, TeamRole, VersionKind,
    },
    eth::EthAddress,
};
use serde_json::json;
use sqlx::{AssertSqlSafe, Connection, PgConnection};

const POSTGRES_URL: &str = "LEDGERSCOPE_TEST_POSTGRES_URL";

struct HttpsOnly;

#[async_trait::async_trait]
impl RpcNodeProbe for HttpsOnly {
    async fn probe(
        &self,
        _chain_id: u64,
        url: &str,
        _headers: &[RpcHeader],
    ) -> Result<String, String> {
        url.starts_with("https://")
            .then(|| url.trim_end_matches('/').to_owned())
            .ok_or_else(|| "the node did not pass the check".to_owned())
    }
}

struct Harness {
    auth: AuthService,
    teams: TeamService,
    canvases: CanvasService,
    labels: LabelService,
    rpc_nodes: RpcNodeService,
    admin_url: String,
    database: String,
}

impl Harness {
    async fn start() -> Option<Self> {
        let Ok(admin_url) = std::env::var(POSTGRES_URL) else {
            eprintln!("{POSTGRES_URL} is not set, skipping");
            return None;
        };

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let database = format!("ledgerscope_test_{nanos}");
        let mut admin = PgConnection::connect(&admin_url).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("create database {database}")))
            .execute(&mut admin)
            .await
            .unwrap();

        let (base, _) = admin_url.rsplit_once('/').unwrap();
        let store = Arc::new(
            PgAccounts::connect(&format!("{base}/{database}"), 4)
                .await
                .unwrap(),
        );
        store.migrate().await.unwrap();

        let hasher = Arc::new(Argon2Hasher);
        let tokens = Arc::new(RandomTokens);
        Some(Self {
            auth: AuthService::new(
                store.clone(),
                store.clone(),
                hasher,
                tokens.clone(),
                time::Duration::days(1),
                true,
            ),
            teams: TeamService::new(store.clone(), store.clone()),
            canvases: CanvasService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                tokens,
                64 * 1024,
            ),
            labels: LabelService::new(
                store.clone(),
                Arc::new(Gate::new(
                    store.clone(),
                    store.clone(),
                    Vec::<String>::new(),
                )),
            ),
            rpc_nodes: RpcNodeService::new(store, Arc::new(HttpsOnly), 2),
            admin_url,
            database,
        })
    }

    async fn stop(self) {
        drop(self.auth);
        drop(self.teams);
        drop(self.canvases);
        drop(self.labels);
        drop(self.rpc_nodes);
        let mut admin = PgConnection::connect(&self.admin_url).await.unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "drop database if exists {} with (force)",
            self.database
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn accounts_teams_canvases_and_labels_hold_together() {
    let Some(h) = Harness::start().await else {
        return;
    };

    let alice = h
        .auth
        .register("Alice@Example.com", "Alice", "alice password 1")
        .await
        .unwrap();
    assert_eq!(alice.user.email.as_str(), "alice@example.com");
    assert!(matches!(
        h.auth
            .register("alice@example.com", "Again", "another password")
            .await,
        Err(AccountError::Conflict(_))
    ));
    let bob = h
        .auth
        .register("bob@example.com", "Bob", "bob password 12")
        .await
        .unwrap();
    let carol = h
        .auth
        .register("carol@example.com", "Carol", "carol password 1")
        .await
        .unwrap();

    assert!(matches!(
        h.auth.login("alice@example.com", "wrong password").await,
        Err(AccountError::Invalid(_))
    ));
    assert!(matches!(
        h.auth.login("nobody@example.com", "whatever pass").await,
        Err(AccountError::Invalid(_))
    ));
    let again = h
        .auth
        .login(" ALICE@example.com ", "alice password 1")
        .await
        .unwrap();
    assert_eq!(
        h.auth.authenticate(&again.token).await.unwrap().unwrap().id,
        alice.user.id
    );
    h.auth.logout(&again.token).await.unwrap();
    assert!(h.auth.authenticate(&again.token).await.unwrap().is_none());
    assert!(h.auth.authenticate("garbage").await.unwrap().is_none());

    let renewed = h
        .auth
        .change_password(&alice.user, "alice password 1", "alice password 2")
        .await
        .unwrap();
    assert!(h.auth.authenticate(&alice.token).await.unwrap().is_none());
    assert!(h.auth.authenticate(&renewed.token).await.unwrap().is_some());
    let alice = renewed;

    let team = h.teams.create(&alice.user, "Investigations").await.unwrap();
    let team_id = team.team.id;
    h.teams
        .add_member(&alice.user, team_id, "bob@example.com", TeamRole::Editor)
        .await
        .unwrap();
    assert!(matches!(
        h.teams
            .add_member(&alice.user, team_id, "bob@example.com", TeamRole::Viewer)
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.teams
            .add_member(&bob.user, team_id, "carol@example.com", TeamRole::Viewer)
            .await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(matches!(
        h.teams
            .remove_member(&alice.user, team_id, alice.user.id)
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.teams
            .change_role(&alice.user, team_id, alice.user.id, TeamRole::Admin)
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert_eq!(h.teams.members(&bob.user, team_id).await.unwrap().len(), 2);
    assert!(matches!(
        h.teams.members(&carol.user, team_id).await,
        Err(AccountError::NotFound(_))
    ));
    assert_eq!(h.teams.list(&bob.user).await.unwrap()[0].members, 2);

    let personal = h
        .canvases
        .create(
            &alice.user,
            NewCanvas {
                owner: Owner::User(alice.user.id),
                title: "Mixer trail".to_owned(),
                chain_id: 1,
                document: json!({"roots": ["0xabc"]}),
            },
        )
        .await
        .unwrap();
    let shared = h
        .canvases
        .create(
            &bob.user,
            NewCanvas {
                owner: Owner::Team(team_id),
                title: "Team board".to_owned(),
                chain_id: 728_126_428,
                document: json!({}),
            },
        )
        .await
        .unwrap();
    assert_eq!(shared.access, CanvasAccess::Edit);
    assert!(matches!(
        h.canvases
            .create(
                &alice.user,
                NewCanvas {
                    owner: Owner::User(alice.user.id),
                    title: "Bad".to_owned(),
                    chain_id: 1,
                    document: json!([1, 2]),
                }
            )
            .await,
        Err(AccountError::Invalid(_))
    ));

    assert_eq!(h.canvases.list(&alice.user).await.unwrap().len(), 2);
    assert_eq!(h.canvases.list(&bob.user).await.unwrap().len(), 1);
    assert!(h.canvases.list(&carol.user).await.unwrap().is_empty());
    assert!(matches!(
        h.canvases
            .open(&carol.user, personal.summary.id, OpenAt::Preferred)
            .await,
        Err(AccountError::NotFound(_))
    ));

    h.canvases
        .share(
            &alice.user,
            personal.summary.id,
            "carol@example.com",
            ShareAccess::View,
        )
        .await
        .unwrap();
    let (seen, document, _) = h
        .canvases
        .open(&carol.user, personal.summary.id, OpenAt::Preferred)
        .await
        .unwrap();
    assert_eq!(seen.access, CanvasAccess::View);
    assert_eq!(document, json!({"roots": ["0xabc"]}));
    assert!(matches!(
        h.canvases
            .update(&carol.user, personal.summary.id, CanvasPatch::default(), 1)
            .await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(matches!(
        h.canvases
            .share(
                &bob.user,
                shared.summary.id,
                "carol@example.com",
                ShareAccess::Edit
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));

    let updated = h
        .canvases
        .update(
            &alice.user,
            personal.summary.id,
            CanvasPatch {
                title: Some("Mixer trail, day 2".to_owned()),
                document: Some(json!({"roots": ["0xabc", "0xdef"]})),
                ..CanvasPatch::default()
            },
            1,
        )
        .await
        .unwrap();
    assert_eq!(updated.summary.version, 2);
    assert_eq!(updated.summary.title.as_str(), "Mixer trail, day 2");
    assert!(matches!(
        h.canvases
            .update(&alice.user, personal.summary.id, CanvasPatch::default(), 1)
            .await,
        Err(AccountError::Conflict(_))
    ));

    let snapshots = h
        .canvases
        .versions(&alice.user, personal.summary.id)
        .await
        .unwrap();
    assert_eq!(snapshots.len(), 2);
    assert!(
        snapshots
            .iter()
            .all(|version| version.kind == VersionKind::Snapshot)
    );
    assert_eq!(snapshots[1].label, "Created");

    let drafted = json!({"roots": ["0xabc", "0xdef", "0x123"]});
    let autosave = h
        .canvases
        .autosave(&alice.user, personal.summary.id, drafted.clone())
        .await
        .unwrap();
    assert!(matches!(
        h.canvases
            .autosave(&carol.user, personal.summary.id, json!({}))
            .await,
        Err(AccountError::Forbidden(_))
    ));
    let (_, latest, opened) = h
        .canvases
        .open(&alice.user, personal.summary.id, OpenAt::Preferred)
        .await
        .unwrap();
    assert_eq!(latest, drafted);
    assert!(matches!(opened, Opened::Version(version) if version.id == autosave.id));
    let (_, saved, opened) = h
        .canvases
        .open(&alice.user, personal.summary.id, OpenAt::Snapshot)
        .await
        .unwrap();
    assert_eq!(saved, json!({"roots": ["0xabc", "0xdef"]}));
    assert!(matches!(opened, Opened::Head));
    let (_, first, _) = h
        .canvases
        .open(
            &alice.user,
            personal.summary.id,
            OpenAt::Version(snapshots[1].id),
        )
        .await
        .unwrap();
    assert_eq!(first, json!({"roots": ["0xabc"]}));

    for _ in 0..KEPT_AUTOSAVES + 3 {
        h.canvases
            .autosave(&alice.user, personal.summary.id, drafted.clone())
            .await
            .unwrap();
    }
    let kept = h
        .canvases
        .versions(&alice.user, personal.summary.id)
        .await
        .unwrap();
    assert_eq!(
        kept.iter()
            .filter(|version| version.kind == VersionKind::Autosave)
            .count(),
        KEPT_AUTOSAVES
    );

    let switched = h
        .canvases
        .update(
            &alice.user,
            personal.summary.id,
            CanvasPatch {
                opening: Some(CanvasOpening::Snapshot),
                ..CanvasPatch::default()
            },
            2,
        )
        .await
        .unwrap();
    assert_eq!(switched.summary.opening, CanvasOpening::Snapshot);
    let (_, preferred, _) = h
        .canvases
        .open(&alice.user, personal.summary.id, OpenAt::Preferred)
        .await
        .unwrap();
    assert_eq!(preferred, json!({"roots": ["0xabc", "0xdef"]}));
    h.canvases
        .delete_version(&alice.user, personal.summary.id, snapshots[1].id)
        .await
        .unwrap();
    assert_eq!(
        h.canvases
            .versions(&alice.user, personal.summary.id)
            .await
            .unwrap()
            .len(),
        KEPT_AUTOSAVES + 1
    );

    let (link, token) = h
        .canvases
        .create_link(&alice.user, personal.summary.id)
        .await
        .unwrap();
    let public = h.canvases.open_public(&token).await.unwrap();
    assert_eq!(public.document, json!({"roots": ["0xabc", "0xdef"]}));
    h.canvases
        .revoke_link(&alice.user, personal.summary.id, link.id)
        .await
        .unwrap();
    assert!(matches!(
        h.canvases.open_public(&token).await,
        Err(AccountError::NotFound(_))
    ));
    assert_eq!(
        h.canvases
            .links(&alice.user, personal.summary.id)
            .await
            .unwrap()
            .len(),
        1
    );

    h.canvases
        .unshare(&carol.user, personal.summary.id, carol.user.id)
        .await
        .unwrap();
    assert!(h.canvases.list(&carol.user).await.unwrap().is_empty());

    let wallet = EthAddress::from([7; 20]);
    h.labels
        .create(
            &Actor::session(alice.user.clone()),
            NewLabel {
                scope: ScopeInput::User,
                chain_id: 1,
                address: wallet,
                value: "Suspect".to_owned(),
                note: "seen at the mixer".to_owned(),
                share_with: Vec::new(),
            },
        )
        .await
        .unwrap();
    let team_label = h
        .labels
        .create(
            &Actor::session(bob.user.clone()),
            NewLabel {
                scope: ScopeInput::Team { team_id },
                chain_id: 1,
                address: wallet,
                value: "Exchange deposit".to_owned(),
                note: String::new(),
                share_with: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        h.labels
            .create(
                &Actor::session(alice.user.clone()),
                NewLabel {
                    scope: ScopeInput::User,
                    chain_id: 1,
                    address: wallet,
                    value: "suspect".to_owned(),
                    note: String::new(),
                    share_with: Vec::new(),
                }
            )
            .await,
        Err(AccountError::Conflict(_))
    ));

    let for_alice = h.labels.for_graph(&alice.user, 1, &[wallet]).await.unwrap();
    let names: Vec<(&str, &str)> = for_alice[&wallet]
        .iter()
        .map(|label| (label.value(), label.source()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Suspect", "you"),
            ("Exchange deposit", "team:Investigations")
        ]
    );
    assert_eq!(
        h.labels.for_graph(&bob.user, 1, &[wallet]).await.unwrap()[&wallet].len(),
        1
    );
    assert!(
        h.labels
            .for_graph(&carol.user, 1, &[wallet])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        h.labels
            .for_graph(&alice.user, 10, &[wallet])
            .await
            .unwrap()
            .is_empty()
    );

    h.teams
        .change_role(&alice.user, team_id, bob.user.id, TeamRole::Viewer)
        .await
        .unwrap();
    let bobs = h
        .labels
        .visible(&Actor::session(bob.user.clone()), Some(1), None)
        .await
        .unwrap();
    assert_eq!(bobs[0].access, LabelAccess::Read);
    assert!(matches!(
        h.labels
            .update(
                &Actor::session(bob.user.clone()),
                team_label.label.id,
                LabelChange {
                    value: "Renamed".to_owned(),
                    note: String::new(),
                    share_with: None,
                },
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    h.labels
        .update(
            &Actor::session(alice.user.clone()),
            team_label.label.id,
            LabelChange {
                value: "Binance deposit".to_owned(),
                note: String::new(),
                share_with: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        h.labels
            .visible(&Actor::session(carol.user.clone()), None, None)
            .await
            .unwrap()
            .len(),
        0
    );

    let on_canvas = Actor::session(alice.user.clone()).on_canvas(Some(personal.summary.id));
    let canvas_scope = ScopeInput::Canvas {
        canvas_id: personal.summary.id,
    };
    h.labels
        .create(
            &on_canvas,
            NewLabel {
                scope: canvas_scope.clone(),
                chain_id: 1,
                address: wallet,
                value: "Only on this board".to_owned(),
                note: String::new(),
                share_with: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        h.labels
            .create(
                &Actor::session(carol.user.clone()),
                NewLabel {
                    scope: canvas_scope,
                    chain_id: 1,
                    address: wallet,
                    value: "Intruder".to_owned(),
                    note: String::new(),
                    share_with: Vec::new(),
                }
            )
            .await,
        Err(AccountError::NotFound(_))
    ));
    assert!(matches!(
        h.labels
            .create(
                &Actor::session(alice.user.clone()),
                NewLabel {
                    scope: ScopeInput::Global,
                    chain_id: 1,
                    address: wallet,
                    value: "Everyone".to_owned(),
                    note: String::new(),
                    share_with: Vec::new(),
                }
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    let plain = h
        .labels
        .visible(
            &Actor::session(alice.user.clone()),
            Some(1),
            Some(&[wallet]),
        )
        .await
        .unwrap()
        .len();
    let with_canvas = h
        .labels
        .visible(&on_canvas, Some(1), Some(&[wallet]))
        .await
        .unwrap()
        .len();
    assert_eq!(with_canvas, plain + 1);

    let lent = EthAddress::from([8; 20]);
    let shared = h
        .labels
        .create(
            &Actor::session(carol.user.clone()),
            NewLabel {
                scope: ScopeInput::User,
                chain_id: 1,
                address: lent,
                value: "Shared lead".to_owned(),
                note: String::new(),
                share_with: vec![team_id],
            },
        )
        .await
        .unwrap();
    let seen_by_bob = h
        .labels
        .visible(&Actor::session(bob.user.clone()), Some(1), Some(&[lent]))
        .await
        .unwrap();
    assert_eq!(seen_by_bob.len(), 1);
    assert_eq!(seen_by_bob[0].access, LabelAccess::Read);
    assert_eq!(seen_by_bob[0].source(), "team:Investigations");
    assert!(matches!(
        h.labels
            .update(
                &Actor::session(bob.user.clone()),
                shared.label.id,
                LabelChange {
                    value: "Taken over".to_owned(),
                    note: String::new(),
                    share_with: None,
                },
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    h.labels
        .update(
            &Actor::session(carol.user.clone()),
            shared.label.id,
            LabelChange {
                value: "Shared lead".to_owned(),
                note: String::new(),
                share_with: Some(Vec::new()),
            },
        )
        .await
        .unwrap();
    assert!(
        h.labels
            .visible(&Actor::session(bob.user.clone()), Some(1), Some(&[lent]))
            .await
            .unwrap()
            .is_empty()
    );

    h.teams
        .remove_member(&bob.user, team_id, bob.user.id)
        .await
        .unwrap();
    assert!(h.canvases.list(&bob.user).await.unwrap().is_empty());
    h.teams.delete(&alice.user, team_id).await.unwrap();
    assert_eq!(h.canvases.list(&alice.user).await.unwrap().len(), 1);
    assert_eq!(
        h.labels
            .visible(&Actor::session(alice.user.clone()), None, None)
            .await
            .unwrap()
            .len(),
        1
    );

    h.stop().await;
}

#[tokio::test]
async fn personal_rpc_nodes_stay_with_their_owner() {
    let Some(harness) = Harness::start().await else {
        return;
    };

    let alice = harness
        .auth
        .register("rpc-alice@example.com", "Alice", "correct horse battery")
        .await
        .unwrap()
        .user;
    let bob = harness
        .auth
        .register("rpc-bob@example.com", "Bob", "correct horse battery")
        .await
        .unwrap()
        .user;
    let nodes = &harness.rpc_nodes;

    let first = nodes
        .add(&alice, 1, " https://one.example/key/ ", Vec::new())
        .await
        .unwrap();
    assert_eq!(first.url, "https://one.example/key");
    nodes
        .add(&alice, 1, "https://two.example", Vec::new())
        .await
        .unwrap();
    nodes
        .add(&alice, 10, "https://op.example", Vec::new())
        .await
        .unwrap();

    assert!(matches!(
        nodes
            .add(&alice, 1, "https://three.example", Vec::new())
            .await,
        Err(AccountError::Invalid(_))
    ));
    assert!(matches!(
        nodes
            .add(&alice, 10, "https://op.example/", Vec::new())
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        nodes
            .add(&alice, 10, "http://plain.example", Vec::new())
            .await,
        Err(AccountError::Invalid(_))
    ));

    let by_chain = nodes.by_chain(&alice).await.unwrap();
    assert_eq!(by_chain[&1].len(), 2);
    assert_eq!(by_chain[&10][0].url, "https://op.example");
    assert!(nodes.by_chain(&bob).await.unwrap().is_empty());

    assert!(matches!(
        nodes.delete(&bob, first.id).await,
        Err(AccountError::NotFound(_))
    ));
    nodes.delete(&alice, first.id).await.unwrap();
    assert_eq!(nodes.list(&alice, Some(1)).await.unwrap().len(), 1);

    harness.stop().await;
}
