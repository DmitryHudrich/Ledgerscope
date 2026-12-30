use std::{collections::HashMap, sync::Arc};

use adapters::{
    account::{Argon2Hasher, PgAccounts, RandomTokens},
    registry::PgRegistry,
};
use application::{
    account::{AccountError, AuthService, TeamService},
    eth::marks::Marker,
    registry::{
        Actor, AddressItem, ApiKeyService, AttributionService, BatchOutcome, ClaimPayload,
        ClaimService, ClusterService, EntityFilter, EntityPatch, EntityService, ExchangeImport,
        ExchangeRow, ExchangeService, FieldPatch, Gate, GraphEntityService, IdentityService,
        NewAttribution, NewCluster, NewEntity, NewFact, NewField, NewRelation, Page, Path,
        ProvenanceInput, RowOutcome, ScopeInput, TargetInput,
    },
    risk::RegistryMarker,
};
use domain::{
    account::TeamRole,
    chain::{ChainFamily, TRON_MAINNET},
    eth::{EthAddress, SourceKind},
    registry::{
        AddressRole, ClaimStatus, ClusterId, EntityId, EntityKind, FieldKind, Heuristic, KeyScope,
        Method, RelationKind,
    },
};
use sqlx::{AssertSqlSafe, Connection, PgConnection};

const POSTGRES_URL: &str = "LEDGERSCOPE_TEST_POSTGRES_URL";

struct Harness {
    auth: AuthService,
    teams: TeamService,
    entities: Arc<EntityService>,
    clusters: ClusterService,
    attributions: Arc<AttributionService>,
    identity: Arc<IdentityService>,
    claims: ClaimService,
    keys: ApiKeyService,
    graph: GraphEntityService,
    exchanges: ExchangeService,
    gate: Arc<Gate>,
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
        let database = format!("ledgerscope_registry_{nanos}");
        let mut admin = PgConnection::connect(&admin_url).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("create database {database}")))
            .execute(&mut admin)
            .await
            .unwrap();

        let (base, _) = admin_url.rsplit_once('/').unwrap();
        let accounts = Arc::new(
            PgAccounts::connect(&format!("{base}/{database}"), 4)
                .await
                .unwrap(),
        );
        accounts.migrate().await.unwrap();
        let store = Arc::new(PgRegistry::new(accounts.pool().clone()));
        let tokens = Arc::new(RandomTokens);
        let gate = Arc::new(Gate::new(
            accounts.clone(),
            accounts.clone(),
            ["alice@example.com".to_owned()],
        ));
        let attributions = Arc::new(AttributionService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            gate.clone(),
        ));
        let identity = Arc::new(IdentityService::new(
            store.clone(),
            store.clone(),
            gate.clone(),
        ));

        let entities = Arc::new(EntityService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            gate.clone(),
        ));

        Some(Self {
            auth: AuthService::new(
                accounts.clone(),
                accounts.clone(),
                Arc::new(Argon2Hasher),
                tokens.clone(),
                time::Duration::days(1),
                true,
            ),
            teams: TeamService::new(accounts.clone(), accounts.clone()),
            exchanges: ExchangeService::new(
                entities.clone(),
                store.clone(),
                attributions.clone(),
                gate.clone(),
            ),
            entities,
            clusters: ClusterService::new(store.clone(), gate.clone()),
            claims: ClaimService::new(
                store.clone(),
                attributions.clone(),
                identity.clone(),
                gate.clone(),
                HashMap::from([(SourceKind::Provider, 0.9)]),
            ),
            keys: ApiKeyService::new(store.clone(), tokens, 3),
            graph: GraphEntityService::new(
                attributions.clone(),
                store.clone(),
                store,
                gate.clone(),
            ),
            gate,
            attributions,
            identity,
            admin_url,
            database,
        })
    }

    async fn stop(self) {
        drop(self.auth);
        drop(self.teams);
        drop(self.entities);
        drop(self.clusters);
        drop(self.attributions);
        drop(self.identity);
        drop(self.claims);
        drop(self.keys);
        drop(self.graph);
        drop(self.exchanges);
        drop(self.gate);
        let mut admin = PgConnection::connect(&self.admin_url).await.unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "drop database if exists {} with (force)",
            self.database
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }

    async fn actor(&self, email: &str, name: &str) -> Actor {
        Actor::session(
            self.auth
                .register(email, name, "long enough password")
                .await
                .unwrap()
                .user,
        )
    }
}

fn address(byte: u8) -> EthAddress {
    EthAddress::from([byte; 20])
}

fn provenance(method: Method, confidence: f32) -> ProvenanceInput {
    ProvenanceInput {
        method,
        source_name: None,
        confidence,
        evidence: "https://example.com/proof".to_owned(),
    }
}

fn entity(scope: ScopeInput, kind: EntityKind, name: &str, categories: &[&str]) -> NewEntity {
    NewEntity {
        scope,
        kind,
        name: name.to_owned(),
        aliases: Vec::new(),
        parent: None,
        categories: categories.iter().map(|c| (*c).to_owned()).collect(),
        jurisdiction: None,
        website: None,
        description: String::new(),
        risk_override: None,
        share_with: Vec::new(),
    }
}

fn on_address(byte: u8, entity: domain::registry::EntityId) -> NewAttribution {
    NewAttribution {
        target: TargetInput::Address {
            chain_id: 1,
            address: address(byte).to_string(),
        },
        entity_id: entity,
        role: Some(AddressRole::Deposit),
        provenance: provenance(Method::DirectTestTx, 0.98),
        valid_from: None,
        valid_to: None,
    }
}

#[tokio::test]
async fn the_registry_resolves_clusters_entities_and_reverts() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h.actor("alice@example.com", "Alice").await;
    let bob = h.actor("bob@example.com", "Bob").await;
    let carol = h.actor("carol@example.com", "Carol").await;
    let dave = h.actor("dave@example.com", "Dave").await;

    let team = h.teams.create(&bob.user, "Investigations").await.unwrap();
    let team_id = team.team.id;
    h.teams
        .add_member(&bob.user, team_id, "carol@example.com", TeamRole::Viewer)
        .await
        .unwrap();
    let team_scope = ScopeInput::Team { team_id };

    let binance = h
        .entities
        .create(
            &alice,
            entity(
                ScopeInput::Global,
                EntityKind::Organization,
                "Binance",
                &["exchange"],
            ),
        )
        .await
        .unwrap();
    assert!(matches!(
        h.entities
            .create(
                &bob,
                entity(ScopeInput::Global, EntityKind::Organization, "Nope", &[])
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    let garantex = h
        .entities
        .create(
            &alice,
            entity(
                ScopeInput::Global,
                EntityKind::Organization,
                "Garantex",
                &["sanctioned_entity", "p2p_exchange"],
            ),
        )
        .await
        .unwrap();
    assert_eq!(garantex.risk(), Some(domain::registry::Risk::Severe));

    let found = h
        .entities
        .list(
            &dave,
            EntityFilter {
                search: Some("binan".to_owned()),
                ..EntityFilter::default()
            },
            Page::new(None, None),
        )
        .await
        .unwrap();
    assert_eq!(found.items.len(), 1);
    let illicit = h
        .entities
        .list(
            &dave,
            EntityFilter {
                category: Some(domain::registry::CategorySlug::parse("p2p_exchange").unwrap()),
                ..EntityFilter::default()
            },
            Page::new(None, None),
        )
        .await
        .unwrap();
    assert_eq!(illicit.items[0].name, "Garantex");

    let (main, _) = h
        .clusters
        .create(
            &alice,
            NewCluster {
                scope: ScopeInput::Global,
                chain_id: 1,
                addresses: vec![address(1), address(2), address(3)],
                heuristic: Heuristic::DepositPattern,
                reason: "deposit sweeps into one hot wallet".to_owned(),
            },
        )
        .await
        .unwrap();
    assert_eq!(main.size, 3);

    let direct = h
        .attributions
        .create(&alice, &ScopeInput::Global, on_address(1, binance.id))
        .await
        .unwrap();

    let resolved = h
        .attributions
        .resolve(
            &dave,
            &[(1, address(2)), (1, address(9)), (56, address(1))],
            None,
        )
        .await
        .unwrap();
    let spread = resolved[0].best().unwrap();
    assert_eq!(spread.path, Path::Propagation);
    assert_eq!(spread.derived_from, Some(direct.attribution.id));
    assert_eq!(resolved[0].entity.as_ref().unwrap().name, "Binance");
    assert_eq!(resolved[0].cluster.as_ref().unwrap().id, main.id);
    assert!(resolved[1].cluster.is_none() && resolved[1].best().is_none());
    assert!(resolved[2].best().is_none());

    let rival = NewAttribution {
        target: TargetInput::Cluster {
            cluster_id: main.id,
        },
        entity_id: garantex.id,
        role: None,
        provenance: provenance(Method::Osint, 0.4),
        valid_from: None,
        valid_to: None,
    };
    let kept = h
        .attributions
        .create(&alice, &ScopeInput::Global, rival)
        .await
        .unwrap();
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(2))], None)
        .await
        .unwrap();
    assert_eq!(resolved[0].entities.len(), 2);
    assert_eq!(resolved[0].attributions.len(), 2);

    h.attributions
        .retire(&alice, kept.attribution.id, "osint was wrong")
        .await
        .unwrap();
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(2))], None)
        .await
        .unwrap();
    assert_eq!(resolved[0].entities.len(), 1);

    let (split, split_op) = h
        .clusters
        .split(&alice, main.id, vec![address(3)], "a stray address")
        .await
        .unwrap();
    assert_eq!(split.size, 1);
    assert_eq!(h.clusters.get(&alice, main.id).await.unwrap().size, 2);
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(3))], None)
        .await
        .unwrap();
    assert_eq!(resolved[0].cluster.as_ref().unwrap().id, split.id);
    assert!(resolved[0].best().is_none());

    let revert = h
        .clusters
        .revert(&alice, split_op.id, "the split was a mistake")
        .await
        .unwrap();
    assert_eq!(h.clusters.get(&alice, main.id).await.unwrap().size, 3);
    assert!(
        h.clusters
            .get(&alice, split.id)
            .await
            .unwrap()
            .retired_at
            .is_some()
    );
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(3))], None)
        .await
        .unwrap();
    assert_eq!(resolved[0].entity.as_ref().unwrap().name, "Binance");
    assert!(matches!(
        h.clusters.revert(&alice, split_op.id, "again").await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.clusters.revert(&alice, revert.id, "undo the undo").await,
        Err(AccountError::Conflict(_))
    ));

    let (other, _) = h
        .clusters
        .create(
            &alice,
            NewCluster {
                scope: ScopeInput::Global,
                chain_id: 1,
                addresses: vec![address(4)],
                heuristic: Heuristic::CommonFunder,
                reason: "one funder".to_owned(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        h.clusters
            .create(
                &alice,
                NewCluster {
                    scope: ScopeInput::Global,
                    chain_id: 1,
                    addresses: vec![address(4)],
                    heuristic: Heuristic::Manual,
                    reason: "twice".to_owned(),
                },
            )
            .await,
        Err(AccountError::Conflict(_))
    ));
    let (merged, merge_op) = h
        .clusters
        .merge(&alice, vec![main.id, other.id], None, "same owner")
        .await
        .unwrap();
    assert_eq!(merged.id, main.id);
    assert_eq!(merged.size, 4);
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(4))], None)
        .await
        .unwrap();
    assert_eq!(resolved[0].entity.as_ref().unwrap().name, "Binance");
    h.clusters
        .revert(&alice, merge_op.id, "different owners after all")
        .await
        .unwrap();
    assert_eq!(h.clusters.get(&alice, main.id).await.unwrap().size, 3);
    let restored = h.clusters.get(&alice, other.id).await.unwrap();
    assert!(restored.retired_at.is_none() && restored.merged_into.is_none());
    assert_eq!(restored.size, 1);

    let history = h
        .clusters
        .history(&dave, main.id, Page::new(None, None))
        .await
        .unwrap();
    let kinds: Vec<&str> = history.items.iter().map(|op| op.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "revert",
            "cluster_merge",
            "revert",
            "cluster_split",
            "attribution_retire",
            "attribution_create",
            "attribution_create",
            "cluster_create"
        ]
    );
    let first = h
        .clusters
        .history(&dave, main.id, Page::new(Some(3), None))
        .await
        .unwrap();
    let rest = h
        .clusters
        .history(&dave, main.id, Page::new(Some(10), first.next))
        .await
        .unwrap();
    assert_eq!(first.items.len() + rest.items.len(), 8);
    assert!(rest.next.is_none());

    let suspect = h
        .entities
        .create(
            &bob,
            entity(team_scope.clone(), EntityKind::Person, "Suspect", &["scam"]),
        )
        .await
        .unwrap();
    h.attributions
        .create(&bob, &team_scope, on_address(1, suspect.id))
        .await
        .unwrap();
    let seen_by_carol = h
        .attributions
        .resolve(&carol, &[(1, address(1))], None)
        .await
        .unwrap();
    assert_eq!(seen_by_carol[0].attributions.len(), 2);
    assert_eq!(seen_by_carol[0].entities.len(), 2);
    let seen_by_dave = h
        .attributions
        .resolve(&dave, &[(1, address(1))], None)
        .await
        .unwrap();
    assert_eq!(seen_by_dave[0].attributions.len(), 1);
    assert!(matches!(
        h.entities.get(&dave, suspect.id).await,
        Err(AccountError::NotFound(_))
    ));
    assert!(matches!(
        h.entities
            .update(&carol, suspect.id, EntityPatch::default())
            .await,
        Err(AccountError::Forbidden(_))
    ));

    let fact = |field: &str, value: &str| NewFact {
        entity_id: suspect.id,
        field: field.to_owned(),
        value: value.to_owned(),
        provenance: provenance(Method::Osint, 0.7),
        observed_at: None,
    };
    h.identity
        .add_fact(&bob, &team_scope, fact("twitter", "@suspect_1"))
        .await
        .unwrap();
    h.identity
        .add_fact(&bob, &team_scope, fact("email", "Suspect@Mail.io"))
        .await
        .unwrap();
    assert!(matches!(
        h.identity
            .add_fact(&bob, &team_scope, fact("twitter", "suspect_1"))
            .await,
        Err(AccountError::Conflict(_))
    ));
    assert!(matches!(
        h.identity
            .add_fact(&bob, &team_scope, fact("legal_name", "Suspect LLC"))
            .await,
        Err(AccountError::Invalid(_))
    ));
    let as_bob = h.entities.get(&bob, suspect.id).await.unwrap();
    let email = as_bob
        .facts
        .iter()
        .find(|f| f.field_key == "email")
        .unwrap();
    assert_eq!(email.value.as_deref(), Some("suspect@mail.io"));
    let as_carol = h.entities.get(&carol, suspect.id).await.unwrap();
    let email = as_carol
        .facts
        .iter()
        .find(|f| f.field_key == "email")
        .unwrap();
    assert!(email.value.is_none());
    let twitter = as_carol
        .facts
        .iter()
        .find(|f| f.field_key == "twitter")
        .unwrap();
    assert_eq!(twitter.value.as_deref(), Some("suspect_1"));

    let fields = h.identity.fields(&bob).await.unwrap();
    let twitter_field = fields.iter().find(|f| f.key.as_str() == "twitter").unwrap();
    assert!(matches!(
        h.identity
            .update_field(
                &alice,
                twitter_field.id,
                FieldPatch {
                    key: Some("x".to_owned()),
                    ..FieldPatch::default()
                },
            )
            .await,
        Err(AccountError::Unprocessable(_))
    ));

    let minted = h
        .keys
        .create(
            &alice.user,
            "ofac importer",
            KeyScope::Write,
            SourceKind::Provider,
        )
        .await
        .unwrap();
    let importer = h.keys.authenticate(&minted.token).await.unwrap().unwrap();
    assert_eq!(importer.source_kind(), SourceKind::Provider);
    let reader = h
        .keys
        .create(&dave.user, "dashboard", KeyScope::Read, SourceKind::User)
        .await
        .unwrap();
    let reader = h.keys.authenticate(&reader.token).await.unwrap().unwrap();
    assert!(matches!(
        h.entities
            .create(
                &reader,
                entity(ScopeInput::User, EntityKind::Person, "x", &[])
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(h.keys.authenticate("lsk_nonsense").await.unwrap().is_none());

    let sure = h
        .claims
        .submit(
            &importer,
            &ScopeInput::Global,
            ClaimPayload::Fact(NewFact {
                entity_id: garantex.id,
                field: "registration_number".to_owned(),
                value: "1197746314436".to_owned(),
                provenance: provenance(Method::SanctionsList, 0.95),
                observed_at: None,
            }),
        )
        .await
        .unwrap();
    assert_eq!(sure.status, ClaimStatus::Accepted);
    assert!(sure.result_id.is_some());
    let unsure = h
        .claims
        .submit(
            &importer,
            &ScopeInput::Global,
            ClaimPayload::Attribution(NewAttribution {
                provenance: provenance(Method::SanctionsList, 0.5),
                ..on_address(7, garantex.id)
            }),
        )
        .await
        .unwrap();
    assert_eq!(unsure.status, ClaimStatus::Pending);
    let accepted = h
        .claims
        .accept(&alice, unsure.id, "checked against the sdn list")
        .await
        .unwrap();
    assert_eq!(accepted.status, ClaimStatus::Accepted);
    let resolved = h
        .attributions
        .resolve(&dave, &[(1, address(7))], None)
        .await
        .unwrap();
    let best = resolved[0].best().unwrap();
    assert_eq!(
        best.attribution.provenance.source_kind,
        SourceKind::Provider
    );
    assert_eq!(best.attribution.provenance.source_name, "ofac importer");
    assert!(matches!(
        h.claims.reject(&alice, unsure.id, "late").await,
        Err(AccountError::Conflict(_))
    ));

    h.stop().await;
}

#[tokio::test]
async fn a_batch_of_addresses_keeps_an_outcome_per_row() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h.actor("alice@example.com", "Alice").await;
    let scope = ScopeInput::Global;
    let shop = h
        .entities
        .create(
            &alice,
            entity(scope.clone(), EntityKind::Organization, "Shop", &[]),
        )
        .await
        .unwrap();
    let (cluster, _) = h
        .clusters
        .create(
            &alice,
            NewCluster {
                scope: scope.clone(),
                chain_id: 1,
                addresses: vec![address(2)],
                heuristic: Heuristic::Manual,
                reason: "one address".to_owned(),
            },
        )
        .await
        .unwrap();
    let held = h
        .attributions
        .create(&alice, &scope, on_address(1, shop.id))
        .await
        .unwrap();

    let items = || -> Vec<AddressItem> {
        [1, 2, 3, 2]
            .map(|byte| AddressItem {
                chain_id: 1,
                address: address(byte),
                role: Some(AddressRole::HotWallet),
            })
            .to_vec()
    };
    let source = provenance(Method::Osint, 0.6);
    let batch = h
        .attributions
        .attribute_many(&alice, &scope, shop.id, items(), &source)
        .await
        .unwrap();
    let order: Vec<EthAddress> = batch.iter().map(|item| item.address).collect();
    assert_eq!(order, [address(1), address(2), address(3)]);
    assert!(matches!(
        batch[0].outcome,
        BatchOutcome::AlreadyThere(id) if id == held.attribution.id
    ));
    let BatchOutcome::Attributed(made) = &batch[1].outcome else {
        panic!("the second address was not attributed");
    };
    assert_eq!(made.operation.clusters, [cluster.id]);
    let stored = h
        .attributions
        .get(&alice, made.attribution.id)
        .await
        .unwrap();
    assert_eq!(stored.role, AddressRole::HotWallet);
    assert_eq!(stored.provenance.evidence, source.evidence);
    assert_eq!(stored.added_by_op, made.operation.id);

    h.clusters
        .revert(&alice, made.operation.id, "a wrong address")
        .await
        .unwrap();
    let left = h
        .entities
        .attributions(&alice, shop.id, Page::new(None, None))
        .await
        .unwrap();
    assert_eq!(left.items.len(), 2);

    let nowhere = h
        .attributions
        .attribute_many(&alice, &scope, EntityId::new(), items(), &source)
        .await
        .unwrap();
    assert_eq!(nowhere.len(), 3);
    assert!(nowhere.iter().all(|item| matches!(
        item.outcome,
        BatchOutcome::Failed(AccountError::NotFound("entity"))
    )));

    let lost = ClusterId::new();
    let missing = h
        .clusters
        .merge(&alice, vec![cluster.id, lost], None, "same owner")
        .await;
    assert!(matches!(missing, Err(AccountError::NotFound("cluster"))));

    h.stop().await;
}

#[tokio::test]
async fn facts_relations_and_keys_are_handled_together() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h.actor("alice@example.com", "Alice").await;
    let scope = ScopeInput::Global;
    let mut made = Vec::new();
    for (byte, name) in [(1, "First"), (2, "Second")] {
        let one = h
            .entities
            .create(
                &alice,
                entity(scope.clone(), EntityKind::Organization, name, &[]),
            )
            .await
            .unwrap();
        h.attributions
            .create(&alice, &scope, on_address(byte, one.id))
            .await
            .unwrap();
        for (field, value) in [("tax_code", format!("{name} 1")), ("desk", name.to_owned())] {
            h.identity
                .add_fact(
                    &alice,
                    &scope,
                    NewFact {
                        entity_id: one.id,
                        field: field.to_owned(),
                        value,
                        provenance: provenance(Method::Osint, 0.7),
                        observed_at: None,
                    },
                )
                .await
                .unwrap();
        }
        made.push(one.id);
    }
    let facts = h.entities.get(&alice, made[1]).await.unwrap().facts;
    h.identity
        .add_relation(
            &alice,
            &scope,
            NewRelation {
                from_entity: made[0],
                to_entity: made[1],
                kind: RelationKind::Controls,
                provenance: provenance(Method::Osint, 0.7),
                facts: vec![facts[0].id],
                valid_from: None,
                valid_to: None,
            },
        )
        .await
        .unwrap();

    let overlay = h
        .graph
        .overlay(&alice, 1, &[address(1), address(2)])
        .await
        .unwrap();
    assert_eq!(overlay.entities.len(), 2);
    for graph in &overlay.entities {
        assert_eq!(graph.relations.len(), 1);
        assert_eq!(graph.facts.len(), 2);
        assert!(
            graph
                .facts
                .iter()
                .all(|fact| fact.entity == graph.entity.id)
        );
    }

    let field = h
        .identity
        .create_field(
            &alice,
            NewField {
                scope: scope.clone(),
                key: "tax_code".to_owned(),
                label: "Tax code".to_owned(),
                kind: FieldKind::Text,
                applies_to: Vec::new(),
                multiple: false,
                sensitive: false,
                options: Vec::new(),
                position: 0,
            },
        )
        .await
        .unwrap();
    let adopted = h
        .identity
        .adopt_unknown(&alice, "tax_code", field.id)
        .await
        .unwrap();
    assert_eq!((adopted.adopted, adopted.left), (2, 0));
    let retired = h.identity.retire_unknown(&alice, "desk").await.unwrap();
    assert_eq!(retired, 2);
    let facts = h.entities.get(&alice, made[0]).await.unwrap().facts;
    assert_eq!(facts.len(), 1);
    assert!(facts[0].known);
    assert_eq!(facts[0].value.as_deref(), Some("First 1"));

    let mut tokens = Vec::new();
    for _ in 0..2 {
        tokens.push(
            h.keys
                .rotate(&alice.user, "agent", KeyScope::Write, SourceKind::Agent)
                .await
                .unwrap()
                .token,
        );
    }
    assert!(h.keys.authenticate(&tokens[0]).await.unwrap().is_none());
    assert!(h.keys.authenticate(&tokens[1]).await.unwrap().is_some());

    h.stop().await;
}

#[tokio::test]
async fn known_exchange_addresses_are_kept_and_stop_a_trace() {
    let Some(h) = Harness::start().await else {
        return;
    };
    let alice = h.actor("alice@example.com", "Alice").await;
    let bob = h.actor("bob@example.com", "Bob").await;
    let row = |chain_id: u64, address: &str, role: Option<AddressRole>| ExchangeRow {
        chain_id,
        address: address.to_owned(),
        role,
        source: None,
    };
    let import = |scope: ScopeInput, exchange: &str, rows: Vec<ExchangeRow>| ExchangeImport {
        scope,
        exchange: exchange.to_owned(),
        role: Some(AddressRole::Deposit),
        provenance: ProvenanceInput {
            method: Method::Osint,
            source_name: None,
            confidence: 0.8,
            evidence: "https://example.com/proof".to_owned(),
        },
        rows,
    };
    let text = |byte: u8| address(byte).to_string();
    let tron = ChainFamily::Tron.show(&address(1));

    assert!(matches!(
        h.exchanges
            .import(
                &bob,
                import(ScopeInput::Global, "Kraken", vec![row(1, &text(1), None)])
            )
            .await,
        Err(AccountError::Forbidden(_))
    ));
    let nothing = h
        .exchanges
        .import(
            &alice,
            import(ScopeInput::Global, "Kraken", vec![row(1, &tron, None)]),
        )
        .await
        .unwrap();
    assert!(nothing.entity.is_none() && !nothing.created);

    let first = h
        .exchanges
        .import(
            &alice,
            import(
                ScopeInput::Global,
                "Kraken",
                vec![
                    row(1, &text(1), None),
                    row(1, &tron, None),
                    row(TRON_MAINNET, &tron, Some(AddressRole::HotWallet)),
                    row(1, &text(1), None),
                ],
            ),
        )
        .await
        .unwrap();
    assert!(first.created);
    let kraken = first.entity.unwrap();
    assert_eq!(kraken.categories[0].slug, "exchange");
    assert!(matches!(first.rows[0].outcome, RowOutcome::Added(_)));
    assert!(matches!(first.rows[1].outcome, RowOutcome::WrongAddress(_)));
    assert!(matches!(first.rows[2].outcome, RowOutcome::Added(_)));
    assert!(matches!(first.rows[3].outcome, RowOutcome::Repeated(0)));

    let second = h
        .exchanges
        .import(
            &alice,
            import(
                ScopeInput::Global,
                " kraken ",
                vec![row(1, &text(1), None), row(1, &text(2), None)],
            ),
        )
        .await
        .unwrap();
    assert!(!second.created);
    assert_eq!(second.entity.unwrap().id, kraken.id);
    assert!(matches!(
        second.rows[0].outcome,
        RowOutcome::AlreadyThere(_, AddressRole::Deposit)
    ));
    assert!(matches!(second.rows[1].outcome, RowOutcome::Added(_)));

    let taken = h
        .exchanges
        .import(
            &alice,
            import(ScopeInput::Global, "Bybit", vec![row(1, &text(1), None)]),
        )
        .await
        .unwrap();
    assert!(taken.entity.is_none());
    assert!(matches!(
        &taken.rows[0].outcome,
        RowOutcome::Taken(others) if others[0].id == kraken.id
    ));

    let own = h
        .exchanges
        .import(
            &bob,
            import(ScopeInput::User, "Kraken", vec![row(1, &text(3), None)]),
        )
        .await
        .unwrap();
    assert!(!own.created);
    assert_eq!(own.entity.unwrap().id, kraken.id);

    let marks = RegistryMarker::new(h.attributions.clone(), &h.gate, &bob, 1)
        .await
        .unwrap()
        .marks(&[address(1), address(3), address(9)])
        .await
        .unwrap();
    for byte in [1, 3] {
        let mark = &marks[&address(byte)][0];
        assert!(mark.pooled());
        assert_eq!(mark.category, "exchange");
        assert_eq!(mark.note, "deposit: https://example.com/proof");
    }
    assert!(!marks.contains_key(&address(9)));

    h.stop().await;
}
