use std::sync::Arc;

use adapters::account::{Argon2Hasher, PgAccounts, RandomTokens};
use application::{
    account::{
        AccountError, ActorVia, AuthService, BulkAction, CanvasPatch, CanvasService, CaseEdit,
        CaseService, CommentTarget, JournalPage, JournalStore, KEPT_AUTOSAVES, LabelChange,
        LabelMark, LabelService, NewCanvas, NewCase, NewEntry, NewLabel, NewLabels, OpenAt, Opened,
        Place, RpcHeader, RpcNodeProbe, RpcNodeService, SharedRpcNode, SharedRpcStore, SourceInput,
        SubjectKind, TeamService, User,
    },
    registry::{Actor, Gate, ScopeInput},
};
use domain::{
    account::{
        CanvasAccess, CanvasOpening, CasePriority, CaseStatus, CheckState, LabelAccess, LabelId,
        Owner, RpcNodeId, ShareAccess, TeamRole, VersionKind,
    },
    eth::{EthAddress, SourceKind},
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
    cases: CaseService,
    store: Arc<PgAccounts>,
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
            cases: CaseService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                store.clone(),
                store.clone(),
            ),
            store: store.clone(),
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
        drop(self.cases);
        drop(self.store);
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

    assert_eq!(h.auth.currency(&alice.user).await.unwrap(), None);
    h.auth.set_currency(&alice.user, "chf").await.unwrap();
    assert_eq!(
        h.auth.currency(&alice.user).await.unwrap(),
        "CHF".parse().ok()
    );
    assert_eq!(h.auth.currency(&bob.user).await.unwrap(), None);
    assert!(matches!(
        h.auth.set_currency(&alice.user, "francs").await,
        Err(AccountError::Invalid(_))
    ));
    h.auth.set_currency(&alice.user, "").await.unwrap();
    assert_eq!(h.auth.currency(&alice.user).await.unwrap(), None);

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
                source: None,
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
                source: None,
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
                    source: None,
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
                    source: None,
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
                source: None,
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
                source: None,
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
                    source: None,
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
                    source: None,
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
                source: None,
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
                    source: None,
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
                source: None,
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
async fn label_versions_keep_every_edit_until_erased() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h
        .auth
        .register(
            "versions-alice@example.com",
            "Alice",
            "correct horse battery",
        )
        .await
        .unwrap();
    let bob = h
        .auth
        .register("versions-bob@example.com", "Bob", "correct horse battery")
        .await
        .unwrap();
    let actor = Actor::session(alice.user.clone());
    let wallet = EthAddress::from([9; 20]);

    let created = h
        .labels
        .create(
            &actor,
            NewLabel {
                scope: ScopeInput::User,
                chain_id: 1,
                address: wallet,
                value: "Binance hot".to_owned(),
                note: String::new(),
                source: Some(SourceInput {
                    kind: Some(SourceKind::Provider),
                    name: Some("Arkham".to_owned()),
                    reference: Some("https://intel.arkm.com".to_owned()),
                    confidence: None,
                    evidence: None,
                }),
                share_with: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(created.label.source.kind, SourceKind::Provider);
    assert_eq!(created.label.source.name, "Arkham");
    let id = created.label.id;

    assert!(matches!(
        h.labels
            .create(
                &actor,
                NewLabel {
                    scope: ScopeInput::User,
                    chain_id: 1,
                    address: wallet,
                    value: "Unnamed".to_owned(),
                    note: String::new(),
                    source: Some(SourceInput {
                        kind: Some(SourceKind::Provider),
                        name: None,
                        reference: None,
                        confidence: None,
                        evidence: None,
                    }),
                    share_with: Vec::new(),
                },
            )
            .await,
        Err(AccountError::Invalid(_))
    ));

    let edit = |value: &str| LabelChange {
        value: value.to_owned(),
        note: String::new(),
        source: None,
        share_with: None,
    };
    h.labels
        .update(&actor, id, edit("Binance 14"))
        .await
        .unwrap();
    h.labels
        .update(&actor, id, edit("Binance 14"))
        .await
        .unwrap();
    let edited = h
        .labels
        .update(
            &actor,
            id,
            LabelChange {
                source: Some(SourceInput {
                    kind: Some(SourceKind::User),
                    name: None,
                    reference: Some(String::new()),
                    confidence: None,
                    evidence: None,
                }),
                ..edit("Binance 14 hot")
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.label.source.kind, SourceKind::User);
    assert_eq!(edited.label.source.name, "Alice");

    let versions = h.labels.versions(&actor, id).await.unwrap();
    let values: Vec<&str> = versions
        .iter()
        .map(|version| version.value.as_str())
        .collect();
    assert_eq!(values, ["Binance 14 hot", "Binance 14", "Binance hot"]);
    assert!(matches!(
        h.labels
            .versions(&Actor::session(bob.user.clone()), id)
            .await,
        Err(AccountError::NotFound(_))
    ));
    assert!(matches!(
        h.labels
            .delete_version(&Actor::session(bob.user.clone()), id, versions[0].id)
            .await,
        Err(AccountError::NotFound(_))
    ));

    let middle = h
        .labels
        .delete_version(&actor, id, versions[1].id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(middle.label.value.as_str(), "Binance 14 hot");

    let fallen_back = h
        .labels
        .delete_version(&actor, id, versions[0].id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fallen_back.label.value.as_str(), "Binance hot");
    assert_eq!(fallen_back.label.source.name, "Arkham");
    assert_eq!(h.labels.versions(&actor, id).await.unwrap().len(), 1);

    assert!(matches!(
        h.labels.delete_version(&actor, id, versions[0].id).await,
        Err(AccountError::NotFound(_))
    ));
    assert!(
        h.labels
            .delete_version(&actor, id, versions[2].id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        h.labels
            .visible(&actor, Some(1), Some(&[wallet]))
            .await
            .unwrap()
            .is_empty()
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

#[tokio::test]
async fn bulk_label_actions_check_every_label_on_its_own() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h
        .auth
        .register("bulk-alice@example.com", "Alice", "correct horse battery")
        .await
        .unwrap();
    let bob = h
        .auth
        .register("bulk-bob@example.com", "Bob", "correct horse battery")
        .await
        .unwrap();
    let actor = Actor::session(alice.user.clone());
    let stranger = Actor::session(bob.user.clone());
    let team = h.teams.create(&alice.user, "Desk").await.unwrap();
    let new = |scope: ScopeInput| NewLabel {
        scope,
        chain_id: 1,
        address: EthAddress::from([8; 20]),
        value: "Binance".to_owned(),
        note: "seen".to_owned(),
        source: None,
        share_with: Vec::new(),
    };
    let own = h
        .labels
        .create(&actor, new(ScopeInput::User))
        .await
        .unwrap();
    let id = own.label.id;

    let refused = h
        .labels
        .bulk(&stranger, vec![id], BulkAction::Delete)
        .await
        .unwrap();
    assert!(refused[0].outcome.is_err());

    let sourced = h
        .labels
        .bulk(
            &actor,
            vec![id],
            BulkAction::Source(SourceInput {
                kind: Some(SourceKind::Provider),
                name: Some("Arkham".to_owned()),
                reference: None,
                confidence: None,
                evidence: None,
            }),
        )
        .await
        .unwrap();
    assert!(sourced[0].outcome.is_ok());
    assert_eq!(h.labels.versions(&actor, id).await.unwrap().len(), 2);

    let to_team = ScopeInput::Team {
        team_id: team.team.id,
    };
    let moved = h
        .labels
        .bulk(&actor, vec![id], BulkAction::Move(to_team.clone()))
        .await
        .unwrap();
    assert!(moved[0].outcome.is_ok());
    let seen = h.labels.visible(&actor, Some(1), None).await.unwrap();
    assert_eq!(seen[0].label.scope.as_str(), "team");
    assert_eq!(seen[0].label.value.as_str(), "Binance");

    let second = h
        .labels
        .create(&actor, new(ScopeInput::User))
        .await
        .unwrap();
    let clash = h
        .labels
        .bulk(&actor, vec![second.label.id], BulkAction::Move(to_team))
        .await
        .unwrap();
    assert!(matches!(clash[0].outcome, Err(AccountError::Conflict(_))));

    let names = h.labels.authors(&[alice.user.id]).await.unwrap();
    assert_eq!(names, [(alice.user.id, "Alice".to_owned())]);

    let gone = h
        .labels
        .bulk(&actor, vec![id, second.label.id], BulkAction::Delete)
        .await
        .unwrap();
    assert!(gone.iter().all(|item| item.outcome.is_ok()));
    assert!(
        h.labels
            .visible(&actor, Some(1), None)
            .await
            .unwrap()
            .is_empty()
    );

    h.stop().await;
}

#[tokio::test]
async fn label_marks_hide_and_name_per_user() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h
        .auth
        .register("marks-alice@example.com", "Alice", "correct horse battery")
        .await
        .unwrap();
    let actor = Actor::session(alice.user.clone());
    let mark = |value: &str, hidden: bool, main: bool| LabelMark {
        chain_id: 1,
        address: EthAddress::from([9; 20]),
        value: value.to_owned(),
        hidden,
        main,
        confidence: None,
        evidence: None,
    };
    let stored = async || {
        let mut marks: Vec<(String, bool, bool)> = h
            .labels
            .marks(&actor)
            .await
            .unwrap()
            .into_iter()
            .map(|mark| (mark.value, mark.hidden, mark.main))
            .collect();
        marks.sort();
        marks
    };
    let set = async |next: LabelMark| h.labels.set_mark(alice.user.id, next).await;

    set(mark("Binance", false, true)).await.unwrap();
    set(mark("Scam", true, false)).await.unwrap();
    set(mark("Exchange", false, true)).await.unwrap();
    assert_eq!(
        stored().await,
        [
            ("Exchange".to_owned(), false, true),
            ("Scam".to_owned(), true, false)
        ]
    );
    assert!(set(mark("Scam", true, true)).await.is_err());

    set(mark("Scam", false, false)).await.unwrap();
    set(mark("Exchange", true, false)).await.unwrap();
    assert_eq!(stored().await, [("Exchange".to_owned(), true, false)]);

    let rated = |confidence: u8, main: bool| LabelMark {
        confidence: Some(confidence),
        ..mark("Rated", false, main)
    };
    set(rated(40, true)).await.unwrap();
    set(mark("Other", false, true)).await.unwrap();
    let kept = h.labels.marks(&actor).await.unwrap();
    assert!(
        kept.iter()
            .any(|mark| mark.value == "Rated" && mark.confidence == Some(40) && !mark.main)
    );
    assert!(set(rated(101, false)).await.is_err());
    set(rated(100, false)).await.unwrap();
    let left = h.labels.marks(&actor).await.unwrap();
    assert!(left.iter().all(|mark| mark.value != "Rated"));

    let noted = |text: &str| LabelMark {
        evidence: Some(text.to_owned()),
        ..mark("Noted", false, false)
    };
    let history = async || {
        h.labels
            .mark_versions(&actor, 1, EthAddress::from([9; 20]), "Noted")
            .await
            .unwrap()
    };
    set(noted("first")).await.unwrap();
    set(noted("second")).await.unwrap();
    set(noted("second")).await.unwrap();
    let versions = history().await;
    assert_eq!(versions.len(), 2);
    let counted = h.labels.mark_version_counts(&actor).await.unwrap();
    assert!(
        counted
            .iter()
            .any(|entry| entry.2 == "Noted" && entry.3 == 2)
    );
    h.labels
        .delete_mark_version(&actor, versions[0].id)
        .await
        .unwrap();
    let applied = h.labels.marks(&actor).await.unwrap();
    assert!(
        applied
            .iter()
            .any(|mark| mark.evidence.as_deref() == Some("first"))
    );
    h.labels
        .delete_mark_version(&actor, versions[1].id)
        .await
        .unwrap();
    assert!(history().await.is_empty());
    let applied = h.labels.marks(&actor).await.unwrap();
    assert!(applied.iter().all(|mark| mark.value != "Noted"));

    drop((set, stored, history));
    h.stop().await;
}

#[tokio::test]
async fn labels_not_set_by_a_person_get_evidence_by_themselves() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h
        .auth
        .register("evidence@example.com", "Alice", "correct horse battery")
        .await
        .unwrap();
    let actor = Actor::session(alice.user.clone());
    let provider = |name: &str| SourceInput {
        kind: Some(SourceKind::Provider),
        name: Some(name.to_owned()),
        reference: None,
        confidence: None,
        evidence: None,
    };
    let created = h
        .labels
        .create(
            &actor,
            NewLabel {
                scope: ScopeInput::User,
                chain_id: 1,
                address: EthAddress::from([6; 20]),
                value: "Kraken".to_owned(),
                note: "hot wallet".to_owned(),
                source: Some(provider("Arkham")),
                share_with: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        created.label.source.evidence,
        "Reported by the service Arkham; note: hot wallet"
    );
    let renamed = h
        .labels
        .update(
            &actor,
            created.label.id,
            LabelChange {
                value: "Kraken".to_owned(),
                note: String::new(),
                source: Some(provider("TRM")),
                share_with: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.label.source.evidence, "Reported by the service TRM");

    h.stop().await;
}

#[tokio::test]
async fn cases_keep_canvases_comments_and_an_append_only_log() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let mut users = Vec::new();
    for name in ["owner", "editor", "viewer", "stranger"] {
        let session = h
            .auth
            .register(&format!("{name}@example.com"), name, "a long password 1")
            .await
            .unwrap();
        users.push(session.user);
    }
    let [owner, editor, viewer, stranger] = users.try_into().unwrap();
    let team = h.teams.create(&owner, "Desk").await.unwrap().team.id;
    for (email, role) in [
        ("editor@example.com", TeamRole::Editor),
        ("viewer@example.com", TeamRole::Viewer),
    ] {
        h.teams.add_member(&owner, team, email, role).await.unwrap();
    }
    let new = |title: &str| NewCase {
        owner: Owner::Team(team),
        title: title.to_owned(),
        description: "line one\nline two".to_owned(),
        priority: CasePriority::High,
    };

    assert!(matches!(
        h.cases.create(&viewer, new("No")).await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(matches!(
        h.cases.create(&stranger, new("No")).await,
        Err(AccountError::NotFound(_))
    ));
    let case = h.cases.create(&editor, new("Bridge")).await.unwrap();
    let id = case.record.case.id;
    let second = h.cases.create(&editor, new("Other")).await.unwrap();
    assert!(second.record.case.number > case.record.case.number);
    assert!(h.cases.list(&stranger).await.unwrap().is_empty());
    assert!(matches!(
        h.cases.open(&stranger, id).await,
        Err(AccountError::NotFound(_))
    ));

    let shared = "0xAbababababababababababababababababababab";
    let document = |other: &str| json!({"graph": {"nodes": [{"address": shared}, {"address": other}]}, "trace": null});
    let mut canvases = Vec::new();
    for (title, who, other) in [
        ("One", Owner::Team(team), "0x01"),
        ("Two", Owner::Team(team), "0x02"),
        ("Private", Owner::User(editor.id), "0x03"),
    ] {
        let canvas = h
            .canvases
            .create(
                &editor,
                NewCanvas {
                    owner: who,
                    title: title.to_owned(),
                    chain_id: 1,
                    document: document(other),
                },
            )
            .await
            .unwrap();
        canvases.push(canvas.summary.id);
    }
    h.cases.attach(&editor, id, canvases[0]).await.unwrap();
    assert!(
        h.cases
            .shared_addresses(&viewer, id)
            .await
            .unwrap()
            .is_empty()
    );
    h.cases.attach(&editor, id, canvases[1]).await.unwrap();
    assert!(matches!(
        h.cases.attach(&viewer, id, canvases[1]).await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(matches!(
        h.cases.attach(&editor, id, canvases[2]).await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.cases
            .attach(&editor, second.record.case.id, canvases[0])
            .await,
        Err(AccountError::Conflict(_))
    ));
    let common = h.cases.shared_addresses(&viewer, id).await.unwrap();
    assert_eq!(common.len(), 1);
    assert_eq!(common[0].address, shared.to_lowercase());
    assert_eq!(common[0].canvases.len(), 2);
    assert_eq!(h.cases.canvases(&viewer, id).await.unwrap().len(), 2);

    let target = CommentTarget {
        canvas: Some(canvases[0]),
        chain_id: Some(1),
        address: Some(shared.parse::<EthAddress>().unwrap()),
        tx_hash: None,
    };
    let comment = h
        .cases
        .add_comment(&viewer, id, target, "Whose is it?", true)
        .await
        .unwrap();
    assert_eq!(
        h.cases.open(&owner, id).await.unwrap().record.open_checks,
        1
    );
    assert!(matches!(
        h.cases
            .change_comment(&owner, id, comment.id, Some("mine now"), None)
            .await,
        Err(AccountError::Forbidden(_))
    ));
    h.cases
        .change_comment(&viewer, id, comment.id, Some("Whose wallet?"), None)
        .await
        .unwrap();
    let versions = h
        .cases
        .comment_versions(&owner, id, comment.id)
        .await
        .unwrap();
    assert_eq!(versions[0].body, "Whose is it?");
    let settled = h
        .cases
        .change_comment(
            &editor,
            id,
            comment.id,
            None,
            Some(Some(CheckState::Resolved)),
        )
        .await
        .unwrap();
    assert_eq!(settled.check, Some(CheckState::Resolved));
    assert_eq!(settled.resolved_by.as_deref(), Some("editor"));
    assert!(matches!(
        h.cases.delete_comment(&editor, id, comment.id).await,
        Err(AccountError::Forbidden(_))
    ));

    let edit = |version: i64, status: CaseStatus| CaseEdit {
        version,
        status: Some(status),
        ..CaseEdit::default()
    };
    assert!(matches!(
        h.cases
            .update(&editor, id, edit(1, CaseStatus::Closed))
            .await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(matches!(
        h.cases
            .update(&owner, id, edit(1, CaseStatus::Closed))
            .await,
        Err(AccountError::Invalid(_))
    ));
    assert!(matches!(
        h.cases
            .update(
                &owner,
                id,
                CaseEdit {
                    assignee: Some(Some(stranger.id)),
                    ..edit(1, CaseStatus::Active)
                }
            )
            .await,
        Err(AccountError::Invalid(_))
    ));
    let closed = h
        .cases
        .update(
            &owner,
            id,
            CaseEdit {
                resolution: Some("Found".to_owned()),
                ..edit(1, CaseStatus::Closed)
            },
        )
        .await
        .unwrap();
    assert!(closed.record.case.closed_at.is_some());
    assert!(matches!(
        h.cases
            .add_comment(&editor, id, CommentTarget::default(), "late", false)
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.cases
            .update(&owner, id, edit(1, CaseStatus::Active))
            .await,
        Err(AccountError::Conflict(_))
    ));
    h.cases
        .update(&owner, id, edit(2, CaseStatus::Active))
        .await
        .unwrap();

    for (kind, id) in [
        (SubjectKind::Case, id.to_string()),
        (SubjectKind::Canvas, canvases[0].to_string()),
        (SubjectKind::Comment, comment.id.to_string()),
        (SubjectKind::Team, team.to_string()),
        (SubjectKind::User, owner.id.to_string()),
    ] {
        assert!(h.store.snapshot(kind, &id).await.unwrap().is_some());
    }
    for kind in [
        SubjectKind::Label,
        SubjectKind::Entity,
        SubjectKind::Attribution,
        SubjectKind::Fact,
        SubjectKind::Relation,
        SubjectKind::Cluster,
    ] {
        let nobody = id.to_string();
        assert!(h.store.snapshot(kind, &nobody).await.unwrap().is_none());
    }

    let place = h.store.canvas_place(canvases[0]).await.unwrap().unwrap();
    assert_eq!(place.case, Some(id));
    h.store
        .append(&[NewEntry {
            actor: owner.id,
            actor_name: "owner".to_owned(),
            via: ActorVia::Agent,
            via_name: Some("robot".to_owned()),
            action: "canvas.save".to_owned(),
            subject: Some((SubjectKind::Canvas, canvases[0].to_string())),
            title: Some("One".to_owned()),
            details: json!({}),
            place,
        }])
        .await
        .unwrap();
    for sql in [
        "delete from activity_log",
        "update activity_log set action = 'x'",
        "truncate activity_log",
    ] {
        assert!(sqlx::query(sql).execute(h.store.pool()).await.is_err());
    }

    let page = JournalPage {
        before: None,
        limit: 10,
    };
    h.canvases.delete(&owner, canvases[0]).await.unwrap();
    let log = h.cases.log(&viewer, id, page).await.unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].via, "agent");
    assert!(matches!(
        h.cases.team_log(&editor, team, page).await,
        Err(AccountError::Forbidden(_))
    ));
    assert_eq!(h.cases.team_log(&owner, team, page).await.unwrap().len(), 1);

    assert!(matches!(
        h.cases.delete(&editor, id).await,
        Err(AccountError::Forbidden(_))
    ));
    h.cases.delete(&owner, id).await.unwrap();
    assert_eq!(h.canvases.list(&editor).await.unwrap().len(), 2);
    assert_eq!(h.cases.team_log(&owner, team, page).await.unwrap().len(), 1);
    h.stop().await;
}

#[tokio::test]
async fn a_case_carries_its_labels_guests_and_numbers() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let mut users = Vec::new();
    for name in ["owner", "editor", "guest", "friend"] {
        let session = h
            .auth
            .register(&format!("{name}@example.com"), name, "a long password 1")
            .await
            .unwrap();
        users.push(session.user);
    }
    let [owner, editor, guest, friend] = users.try_into().unwrap();
    let team = h.teams.create(&owner, "Desk").await.unwrap().team.id;
    h.teams
        .add_member(&owner, team, "editor@example.com", TeamRole::Editor)
        .await
        .unwrap();
    let new = |owner| NewCase {
        owner,
        title: "Bridge".to_owned(),
        description: String::new(),
        priority: CasePriority::Normal,
    };
    let case = h
        .cases
        .create(&editor, new(Owner::Team(team)))
        .await
        .unwrap();
    let id = case.record.case.id;
    let own = h
        .cases
        .create(&editor, new(Owner::User(editor.id)))
        .await
        .unwrap();
    assert_eq!(
        (case.record.case.number, own.record.case.number),
        (1, 1),
        "each space counts its own cases"
    );
    h.cases.delete(&editor, own.record.case.id).await.unwrap();
    let next = h
        .cases
        .create(&editor, new(Owner::User(editor.id)))
        .await
        .unwrap();
    assert_eq!(next.record.case.number, 2, "a number is never given twice");

    let mut canvases = Vec::new();
    for title in ["In", "Out"] {
        let canvas = h
            .canvases
            .create(
                &editor,
                NewCanvas {
                    owner: Owner::User(editor.id),
                    title: title.to_owned(),
                    chain_id: 1,
                    document: json!({"graph": {"nodes": [{"address": "0x01", "labels": [
                        {"value": "a", "source": "team:Desk"},
                        {"value": "b", "source": "you"},
                        {"value": "c", "source": "case"},
                        {"value": "d", "source": "Etherscan"},
                    ]}], "edges": [{"from": "0x01", "to": "0x02"}]},
                    "positions": {"0x01": {"x": 0, "y": 0}, "0x02": {"x": 5, "y": 5}, "0x03": {"x": "bad"}}}),
                },
            )
            .await
            .unwrap()
            .summary
            .id;
        assert!(h.canvases.transfer(&owner, canvas, team).await.is_err());
        let moved = h.canvases.transfer(&editor, canvas, team).await.unwrap();
        assert_eq!(moved.summary.owner, Owner::Team(team));
        assert!(h.canvases.transfer(&editor, canvas, team).await.is_err());
        h.cases.attach(&editor, id, canvas).await.unwrap();
        canvases.push(canvas);
    }
    h.canvases
        .share(&owner, canvases[0], "friend@example.com", ShareAccess::Edit)
        .await
        .unwrap();

    let on = |user: &User, canvas| Actor::session(user.clone()).on_canvas(Some(canvas));
    let label = |scope, value: &str| NewLabel {
        scope,
        chain_id: 1,
        address: EthAddress::from([7; 20]),
        value: value.to_owned(),
        note: String::new(),
        source: None,
        share_with: Vec::new(),
    };
    let in_case = ScopeInput::Case { case_id: id };
    let made = h
        .labels
        .create(
            &on(&editor, canvases[0]),
            label(in_case.clone(), "Maybe an exchange"),
        )
        .await
        .unwrap();
    h.labels
        .create(
            &on(&editor, canvases[0]),
            label(ScopeInput::Team { team_id: team }, "Team secret"),
        )
        .await
        .unwrap();
    let values = async |actor: Actor| {
        let mut found: Vec<String> = h
            .labels
            .visible(&actor, None, None)
            .await
            .unwrap()
            .iter()
            .map(|item| item.label.value.as_str().to_owned())
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        values(on(&editor, canvases[1])).await,
        ["Maybe an exchange", "Team secret"],
        "a case label shows on every canvas of the case"
    );
    assert_eq!(
        values(Actor::session(editor.clone())).await,
        ["Team secret"]
    );
    assert!(
        values(on(&friend, canvases[0])).await.is_empty(),
        "one shared canvas does not open the case layer"
    );
    let seen = h.canvases.list(&friend).await.unwrap();
    assert_eq!((seen.len(), seen[0].summary.case), (1, None));

    assert!(h.cases.open(&guest, id).await.is_err());
    assert!(
        h.cases
            .invite(&editor, id, "guest@example.com", ShareAccess::View)
            .await
            .is_err()
    );
    assert!(
        h.cases
            .invite(&owner, id, "editor@example.com", ShareAccess::View)
            .await
            .is_err()
    );
    h.cases
        .invite(&owner, id, "guest@example.com", ShareAccess::View)
        .await
        .unwrap();
    let opened = h.cases.open(&guest, id).await.unwrap();
    assert!(opened.guest && opened.access == CanvasAccess::View);
    assert_eq!(h.cases.list(&guest).await.unwrap().len(), 1);
    assert_eq!(h.canvases.list(&guest).await.unwrap().len(), 2);
    assert_eq!(h.cases.canvases(&guest, id).await.unwrap().len(), 2);
    assert_eq!(
        values(on(&guest, canvases[1])).await,
        ["Maybe an exchange"],
        "a guest sees the case labels and not the team ones"
    );
    let previews = h.cases.previews(&guest, id).await.unwrap();
    assert_eq!(previews.len(), 2);
    assert_eq!(
        (previews[0].nodes, previews[0].lines.len()),
        (2, 1),
        "broken positions are skipped"
    );
    let kept = async |user: &User| {
        let (_, document, _) = h
            .canvases
            .open(user, canvases[0], OpenAt::Latest)
            .await
            .unwrap();
        document["graph"]["nodes"][0]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|label| label["value"].as_str().unwrap().to_owned())
            .collect::<String>()
    };
    assert_eq!(kept(&editor).await, "abcd");
    assert_eq!(kept(&guest).await, "cd");
    assert_eq!(kept(&friend).await, "d");
    h.cases
        .add_comment(&guest, id, CommentTarget::default(), "Looks right", false)
        .await
        .unwrap();
    let page = JournalPage {
        before: None,
        limit: 10,
    };
    assert!(h.cases.log(&guest, id, page).await.is_err());
    assert!(h.cases.guests(&guest, id).await.is_err());
    assert!(
        h.canvases
            .autosave(&guest, canvases[0], json!({}))
            .await
            .is_err()
    );
    h.cases
        .invite(&owner, id, "guest@example.com", ShareAccess::Edit)
        .await
        .unwrap();
    h.canvases
        .autosave(&guest, canvases[0], json!({}))
        .await
        .unwrap();
    assert!(h.cases.detach(&guest, id, canvases[0]).await.is_err());
    let version = opened.record.case.version;
    let retitle = CaseEdit {
        version,
        title: Some("Mine".to_owned()),
        ..CaseEdit::default()
    };
    assert!(h.cases.update(&guest, id, retitle).await.is_err());

    let close = CaseEdit {
        version,
        status: Some(CaseStatus::Closed),
        resolution: Some("Done".to_owned()),
        ..CaseEdit::default()
    };
    let closed = h.cases.update(&owner, id, close).await.unwrap();
    assert!(matches!(
        h.canvases.autosave(&owner, canvases[0], json!({})).await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.canvases.delete(&owner, canvases[0]).await,
        Err(AccountError::Conflict(_))
    ));
    assert!(
        h.labels
            .create(&on(&owner, canvases[0]), label(in_case.clone(), "Late"))
            .await
            .is_err()
    );
    let reopen = CaseEdit {
        version: closed.record.case.version,
        status: Some(CaseStatus::Active),
        ..CaseEdit::default()
    };
    h.cases.update(&owner, id, reopen).await.unwrap();
    h.canvases
        .autosave(&owner, canvases[0], json!({}))
        .await
        .unwrap();

    let raised = h
        .labels
        .bulk(
            &on(&editor, canvases[0]),
            vec![made.label.id],
            BulkAction::Move(ScopeInput::Team { team_id: team }),
        )
        .await
        .unwrap();
    assert!(raised[0].outcome.is_ok());
    assert_eq!(
        values(Actor::session(editor.clone())).await,
        ["Maybe an exchange", "Team secret"]
    );

    h.cases.dismiss(&guest, id, guest.id).await.unwrap();
    assert!(h.cases.open(&guest, id).await.is_err());
    assert!(h.canvases.list(&guest).await.unwrap().is_empty());
    h.cases
        .invite(&owner, id, "guest@example.com", ShareAccess::Edit)
        .await
        .unwrap();
    h.teams
        .add_member(&owner, team, "guest@example.com", TeamRole::Viewer)
        .await
        .unwrap();
    assert!(!h.cases.open(&guest, id).await.unwrap().guest);
    h.teams.remove_member(&owner, team, guest.id).await.unwrap();
    assert!(
        h.cases.open(&guest, id).await.is_err(),
        "leaving the team takes the case away"
    );

    h.labels
        .create(&on(&editor, canvases[0]), label(in_case, "Short lived"))
        .await
        .unwrap();
    h.cases.delete(&owner, id).await.unwrap();
    assert_eq!(
        values(on(&editor, canvases[0])).await,
        ["Maybe an exchange", "Team secret"]
    );

    h.stop().await;
}

#[tokio::test]
async fn batches_of_labels_nodes_and_log_entries_keep_every_outcome() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let user = h
        .auth
        .register("batch@example.com", "Batch", "correct horse battery")
        .await
        .unwrap()
        .user;
    let actor = Actor::session(user.clone());
    let wallet = |byte: u8| EthAddress::from([byte; 20]);
    let labels = |bytes: &[u8]| NewLabels {
        scope: ScopeInput::User,
        chain_id: 1,
        addresses: bytes.iter().map(|byte| wallet(*byte)).collect(),
        value: "Desk".to_owned(),
        note: "seen".to_owned(),
        source: None,
        share_with: Vec::new(),
    };
    let first = h
        .labels
        .create_many(&actor, labels(&[1, 1, 2]))
        .await
        .unwrap();
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|item| item.outcome.is_ok()));
    let second = h.labels.create_many(&actor, labels(&[2, 3])).await.unwrap();
    assert!(matches!(
        &second[0].outcome,
        Err(AccountError::Conflict(message)) if message == "this address already carries that label"
    ));
    let id = second[1].outcome.as_ref().unwrap().label.id;
    assert_eq!(h.labels.versions(&actor, id).await.unwrap().len(), 1);

    let lost = LabelId::new();
    let gone = h
        .labels
        .bulk(&actor, vec![id, lost, id], BulkAction::Delete)
        .await
        .unwrap();
    assert_eq!(
        gone.iter()
            .map(|item| (item.id, item.outcome.is_ok()))
            .collect::<Vec<_>>(),
        [(id, true), (lost, false), (id, false)]
    );
    let left = h.labels.visible(&actor, Some(1), None).await.unwrap();
    assert_eq!(left.len(), 2);

    let node = |url: &str| SharedRpcNode {
        id: RpcNodeId::new(),
        chain_id: 1,
        url: url.to_owned(),
        headers: Vec::new(),
        enabled: true,
        source: "chainlist".to_owned(),
        created_at: time::OffsetDateTime::now_utc(),
    };
    let nodes = [
        node("https://a.example"),
        node("https://a.example"),
        node("https://b.example"),
    ];
    let shared: &dyn SharedRpcStore = h.store.as_ref();
    assert_eq!(shared.insert_new(&nodes).await.unwrap(), 2);
    assert_eq!(shared.insert_new(&nodes[..1]).await.unwrap(), 0);
    assert_eq!(shared.list(Some(1)).await.unwrap().len(), 2);

    let entry = |action: &str| NewEntry {
        actor: user.id,
        actor_name: "Batch".to_owned(),
        via: ActorVia::Session,
        via_name: None,
        action: action.to_owned(),
        subject: None,
        title: None,
        details: json!({ "count": 1 }),
        place: Place::default(),
    };
    h.store
        .append(&[entry("one"), entry("two"), entry("three")])
        .await
        .unwrap();
    let page = JournalPage {
        before: None,
        limit: 10,
    };
    let log = h.store.of_actor(user.id, page).await.unwrap();
    let actions: Vec<&str> = log.iter().map(|entry| entry.action.as_str()).collect();
    assert_eq!(actions, ["three", "two", "one"]);

    h.stop().await;
}
