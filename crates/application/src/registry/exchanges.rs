use std::{collections::HashMap, sync::Arc};

use time::OffsetDateTime;

use domain::{
    chain::ChainFamily,
    eth::EthAddress,
    registry::{AddressRole, AttributionId, EntityId, EntityKind, EntityName, Evidence, Scope},
};

use crate::{
    account::AccountError,
    registry::{
        attributions::{
            AddressClaim, AddressItem, AttributionService, BatchOutcome, MAX_BATCH, MAX_LOOKUP,
        },
        entities::{EntityService, NewEntity},
        gate::Gate,
        model::{Actor, Entity, EntityRef, ProvenanceInput, ScopeInput},
        origin::Origin,
        ports::EntityStore,
        resolve::{Path, Resolved},
    },
};

pub const EXCHANGE: &str = "exchange";
const EXCHANGE_CATEGORIES: &[&str] = &[EXCHANGE, "p2p_exchange"];

#[derive(Clone, Debug)]
pub struct ExchangeRow {
    pub chain_id: u64,
    pub address: String,
    pub role: Option<AddressRole>,
    pub source: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExchangeImport {
    pub scope: ScopeInput,
    pub exchange: String,
    pub role: Option<AddressRole>,
    pub provenance: ProvenanceInput,
    pub rows: Vec<ExchangeRow>,
}

#[derive(Debug)]
pub enum RowOutcome {
    Added(AttributionId),
    AlreadyThere(AttributionId, AddressRole),
    Taken(Vec<EntityRef>),
    Repeated(usize),
    WrongAddress(String),
    Failed(AccountError),
}

#[derive(Debug)]
pub struct ImportedRow {
    pub chain_id: u64,
    pub address: String,
    pub role: AddressRole,
    pub outcome: RowOutcome,
}

#[derive(Debug)]
pub struct ExchangeImported {
    pub entity: Option<Entity>,
    pub created: bool,
    pub rows: Vec<ImportedRow>,
}

struct Wanted {
    row: usize,
    chain_id: u64,
    address: EthAddress,
    role: AddressRole,
    evidence: String,
}

pub struct ExchangeService {
    entities: Arc<EntityService>,
    store: Arc<dyn EntityStore>,
    attributions: Arc<AttributionService>,
    gate: Arc<Gate>,
}

impl ExchangeService {
    pub fn new(
        entities: Arc<EntityService>,
        store: Arc<dyn EntityStore>,
        attributions: Arc<AttributionService>,
        gate: Arc<Gate>,
    ) -> Self {
        Self {
            entities,
            store,
            attributions,
            gate,
        }
    }

    pub async fn import(
        &self,
        actor: &Actor,
        import: ExchangeImport,
    ) -> Result<ExchangeImported, AccountError> {
        if import.rows.is_empty() {
            return Err(AccountError::invalid("name at least one address"));
        }
        if import.rows.len() > MAX_BATCH {
            return Err(AccountError::invalid(format!(
                "at most {MAX_BATCH} addresses at a time"
            )));
        }
        let name = EntityName::parse(&import.exchange)?.into_inner();
        Origin::of(actor).provenance(&import.provenance)?;
        let (viewer, scope) = self.gate.scoped(actor, &import.scope).await?;
        viewer.writable(scope)?;
        let visible = viewer.visibility();

        let (mut rows, wanted) = sorted(&import)?;
        let known = pick(
            self.store.entities_named(&name, &visible).await?,
            scope,
            &name,
        )?;

        let items: Vec<(u64, EthAddress)> = wanted
            .iter()
            .map(|item| (item.chain_id, item.address))
            .collect();
        let now = OffsetDateTime::now_utc();
        let mut held = Vec::with_capacity(items.len());
        for chunk in items.chunks(MAX_LOOKUP) {
            held.extend(
                self.attributions
                    .resolve_visible(&visible, chunk, now)
                    .await?,
            );
        }
        let target = known.as_ref().map(|entity| entity.id);
        let mut fresh = Vec::new();
        for (item, resolved) in wanted.into_iter().zip(&held) {
            match standing(resolved, target, scope) {
                Some(outcome) => rows[item.row].outcome = Some(outcome),
                None => fresh.push(item),
            }
        }

        let created = known.is_none() && !fresh.is_empty();
        let entity = match known {
            Some(entity) => Some(entity),
            None if created => Some(self.entities.create(actor, exchange(&import, name)).await?),
            None => None,
        };
        if let Some(entity) = &entity {
            let places: Vec<usize> = fresh.iter().map(|item| item.row).collect();
            let claims = fresh
                .into_iter()
                .map(|item| AddressClaim {
                    item: AddressItem {
                        chain_id: item.chain_id,
                        address: item.address,
                        role: Some(item.role),
                    },
                    provenance: ProvenanceInput {
                        evidence: item.evidence,
                        ..import.provenance.clone()
                    },
                })
                .collect();
            let done = self
                .attributions
                .attribute_claims(actor, &viewer, scope, entity.id, claims)
                .await?;
            for (row, item) in places.into_iter().zip(done) {
                rows[row].outcome = Some(match item.outcome {
                    BatchOutcome::Attributed(made) => RowOutcome::Added(made.attribution.id),
                    BatchOutcome::AlreadyThere(id) => RowOutcome::AlreadyThere(id, rows[row].role),
                    BatchOutcome::Failed(error) => RowOutcome::Failed(error),
                });
            }
        }

        Ok(ExchangeImported {
            entity,
            created,
            rows: rows
                .into_iter()
                .map(|row| ImportedRow {
                    chain_id: row.chain_id,
                    address: row.address,
                    role: row.role,
                    outcome: row.outcome.unwrap_or_else(|| {
                        RowOutcome::Failed(AccountError::Conflict(
                            "the row was not stored, send it again".to_owned(),
                        ))
                    }),
                })
                .collect(),
        })
    }
}

struct Draft {
    chain_id: u64,
    address: String,
    role: AddressRole,
    outcome: Option<RowOutcome>,
}

fn sorted(import: &ExchangeImport) -> Result<(Vec<Draft>, Vec<Wanted>), AccountError> {
    let mut rows = Vec::with_capacity(import.rows.len());
    let mut wanted = Vec::new();
    let mut seen: HashMap<(u64, EthAddress), usize> = HashMap::new();
    for (index, row) in import.rows.iter().enumerate() {
        let line = index + 1;
        let role = row.role.or(import.role).ok_or_else(|| {
            AccountError::invalid(format!(
                "address {line} has no role: deposit, hot_wallet, cold_wallet or unknown"
            ))
        })?;
        let source = row
            .source
            .as_deref()
            .filter(|source| !source.trim().is_empty())
            .unwrap_or(&import.provenance.evidence);
        let evidence = Evidence::parse(source)?.into_inner();
        if evidence.is_empty() {
            return Err(AccountError::invalid(format!(
                "address {line} has no source: give a link or say how it is known"
            )));
        }
        let family = ChainFamily::of(row.chain_id);
        let (address, outcome) = match read(family, &row.address) {
            Err(refused) => (
                row.address.trim().chars().take(80).collect(),
                Some(RowOutcome::WrongAddress(refused)),
            ),
            Ok(address) => {
                let first = *seen.entry((row.chain_id, address)).or_insert(index);
                let outcome = (first != index).then_some(RowOutcome::Repeated(first));
                if outcome.is_none() {
                    wanted.push(Wanted {
                        row: index,
                        chain_id: row.chain_id,
                        address,
                        role,
                        evidence,
                    });
                }
                (family.show(&address), outcome)
            }
        };
        rows.push(Draft {
            chain_id: row.chain_id,
            address,
            role,
            outcome,
        });
    }
    Ok((rows, wanted))
}

fn read(family: ChainFamily, raw: &str) -> Result<EthAddress, String> {
    let digits = raw.trim().trim_start_matches("0x");
    if family == ChainFamily::Tron
        && digits.len() == 40
        && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(
            "this is how evm chains write an address, tron ones start with T or 41".to_owned(),
        );
    }
    family.parse(raw).map_err(|refused| refused.to_string())
}

fn pick(found: Vec<Entity>, scope: Scope, name: &str) -> Result<Option<Entity>, AccountError> {
    let named = |entity: &Entity| entity.name.to_lowercase() == name.to_lowercase();
    let (exchanges, others): (Vec<Entity>, Vec<Entity>) = found
        .into_iter()
        .filter(|entity| scope.can_reference(entity.scope))
        .partition(|entity| {
            entity
                .categories
                .iter()
                .any(|category| EXCHANGE_CATEGORIES.contains(&category.slug.as_str()))
        });
    if exchanges.is_empty() && others.iter().any(named) {
        return Err(AccountError::Conflict(format!(
            "{name} is already in the registry without the exchange category, add the category to it first"
        )));
    }
    Ok(exchanges
        .into_iter()
        .min_by_key(|entity| (entity.scope != scope, !named(entity), entity.id)))
}

fn standing(resolved: &Resolved, target: Option<EntityId>, scope: Scope) -> Option<RowOutcome> {
    let current = || {
        resolved
            .attributions
            .iter()
            .filter(|effective| effective.current)
    };
    let held = current().find(|effective| {
        effective.path == Path::Direct
            && Some(effective.attribution.entity) == target
            && (effective.attribution.scope == scope || effective.attribution.scope.is_global())
    });
    if let Some(held) = held {
        return Some(RowOutcome::AlreadyThere(
            held.attribution.id,
            held.attribution.role,
        ));
    }
    let mut others: Vec<EntityRef> = Vec::new();
    for effective in current().filter(|effective| {
        effective.path != Path::Propagation && Some(effective.attribution.entity) != target
    }) {
        if let Some(entity) = &effective.entity
            && !others.contains(entity)
        {
            others.push(entity.clone());
        }
    }
    (!others.is_empty()).then_some(RowOutcome::Taken(others))
}

fn exchange(import: &ExchangeImport, name: String) -> NewEntity {
    NewEntity {
        scope: import.scope.clone(),
        kind: EntityKind::Organization,
        name,
        aliases: Vec::new(),
        parent: None,
        categories: vec![EXCHANGE.to_owned()],
        jurisdiction: None,
        website: None,
        description: String::new(),
        risk_override: None,
        share_with: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        account::{Owner, UserId},
        chain::{ETHEREUM, TRON_MAINNET},
        registry::{CategoryId, Method, Risk},
    };

    use super::*;
    use crate::registry::model::CategoryRef;

    const EVM: &str = "0x28c6c06298d514db089934071355e5743bf21d60";
    const TRON: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";

    fn row(chain_id: u64, address: &str) -> ExchangeRow {
        ExchangeRow {
            chain_id,
            address: address.to_owned(),
            role: None,
            source: None,
        }
    }

    fn import(rows: Vec<ExchangeRow>) -> ExchangeImport {
        ExchangeImport {
            scope: ScopeInput::User,
            exchange: "Binance".to_owned(),
            role: Some(AddressRole::Deposit),
            provenance: ProvenanceInput {
                method: Method::Osint,
                source_name: None,
                confidence: 0.8,
                evidence: "https://example.com/list".to_owned(),
            },
            rows,
        }
    }

    fn entity(name: &str, scope: Scope, categories: &[&str]) -> Entity {
        let now = OffsetDateTime::now_utc();
        Entity {
            id: EntityId::new(),
            scope,
            shared_with: Vec::new(),
            kind: EntityKind::Organization,
            name: name.to_owned(),
            aliases: Vec::new(),
            parent: None,
            categories: categories
                .iter()
                .map(|slug| CategoryRef {
                    id: CategoryId::new(),
                    slug: (*slug).to_owned(),
                    name: (*slug).to_owned(),
                    default_risk: Risk::Low,
                })
                .collect(),
            jurisdiction: None,
            website: None,
            description: String::new(),
            risk_override: None,
            created_by: UserId::new(),
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn an_address_of_another_family_is_an_error_of_its_row() {
        let (rows, wanted) = sorted(&import(vec![
            row(ETHEREUM, TRON),
            row(TRON_MAINNET, TRON),
            row(ETHEREUM, EVM),
            row(ETHEREUM, "binance"),
            row(TRON_MAINNET, EVM),
        ]))
        .unwrap();

        assert!(matches!(rows[0].outcome, Some(RowOutcome::WrongAddress(_))));
        assert!(rows[1].outcome.is_none() && rows[2].outcome.is_none());
        assert!(matches!(rows[3].outcome, Some(RowOutcome::WrongAddress(_))));
        assert!(matches!(rows[4].outcome, Some(RowOutcome::WrongAddress(_))));
        assert_eq!(rows[1].address, TRON);
        assert_eq!(wanted.len(), 2);
    }

    #[test]
    fn a_repeated_address_points_at_its_first_row() {
        let shouted = EVM.to_uppercase().replace("0X", "0x");
        let (rows, wanted) = sorted(&import(vec![
            row(ETHEREUM, EVM),
            row(56, EVM),
            row(ETHEREUM, &shouted),
        ]))
        .unwrap();

        assert!(rows[1].outcome.is_none());
        assert!(matches!(rows[2].outcome, Some(RowOutcome::Repeated(0))));
        assert_eq!(wanted.len(), 2);
    }

    #[test]
    fn a_row_without_a_source_or_a_role_is_refused() {
        let mut bare = import(vec![row(ETHEREUM, EVM)]);
        bare.provenance.evidence = "  ".to_owned();
        assert!(matches!(sorted(&bare), Err(AccountError::Invalid(_))));
        bare.rows[0].source = Some("told by the desk".to_owned());
        assert_eq!(sorted(&bare).unwrap().1[0].evidence, "told by the desk");
        bare.role = None;
        assert!(matches!(sorted(&bare), Err(AccountError::Invalid(_))));
    }

    #[test]
    fn the_exchange_of_the_same_scope_is_taken_before_the_global_one() {
        let mine = Scope::Owned(Owner::User(UserId::new()));
        let theirs = Scope::Owned(Owner::User(UserId::new()));
        let global = entity("Binance", Scope::Global, &[EXCHANGE]);
        let own = entity("binance", mine, &[EXCHANGE]);
        let foreign = entity("Binance", theirs, &[EXCHANGE]);

        let found = pick(
            vec![global.clone(), foreign.clone(), own.clone()],
            mine,
            "Binance",
        );
        assert_eq!(found.unwrap().unwrap().id, own.id);
        let found = pick(vec![foreign, global.clone(), own], Scope::Global, "Binance");
        assert_eq!(found.unwrap().unwrap().id, global.id);
    }

    #[test]
    fn a_namesake_that_is_not_an_exchange_is_not_taken_silently() {
        let shop = entity("Binance", Scope::Global, &["merchant_services"]);
        assert!(matches!(
            pick(vec![shop], Scope::Global, "Binance"),
            Err(AccountError::Conflict(_))
        ));
        assert!(
            pick(Vec::new(), Scope::Global, "Binance")
                .unwrap()
                .is_none()
        );
    }
}
