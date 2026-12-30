use std::{sync::Arc, time::Duration};

use adapters::{
    eth::{TronGridScreener, tron},
    risk::{EvmFreezes, OfacList, TronFreezes},
};
use application::{
    eth::{
        marks::{LabelMarker, Marker, Markers},
        rules::RuleSet,
        tags::KnownBridges,
    },
    registry::Actor,
    risk::{
        DueWatch, FreezeSource, ListingMarker, OFAC, RegistryMarker, observe, refresh_freezes,
        refresh_sanctions,
    },
};
use domain::{chain::ChainFamily, registry::RuleSetId};
use time::OffsetDateTime;

use crate::{
    auth::accounts,
    config::RiskConfig,
    dto::{account::parse_id, risk::UsedRules},
    routes::ApiError,
    state::{Accounts, AppState},
};

const FEED_PAGES: usize = 40;
const FEED_REST: Duration = Duration::from_secs(20);
const SANCTIONS_CHECK: Duration = Duration::from_secs(3_600);
const WATCH_BATCH: usize = 25;
const WATCH_EVENTS: usize = 400;
const WATCH_PAUSE: Duration = Duration::from_millis(500);
const WATCH_OVERLAP: time::Duration = time::Duration::minutes(10);

fn public_markers(state: &AppState, chain_id: u64) -> Markers {
    let mut markers = Markers::new(vec![Arc::new(KnownBridges::on(chain_id))]);
    if let Some(chain) = state.chain(Some(&chain_id.to_string())) {
        markers.push(Arc::new(LabelMarker::new(chain.labels().clone())));
    }
    if let Some(accounts) = state.accounts() {
        markers.push(Arc::new(ListingMarker::new(
            accounts.risk.listings.clone(),
            chain_id,
            ChainFamily::of(chain_id) == ChainFamily::Evm,
        )));
    }
    markers
}

pub async fn markers(
    state: &AppState,
    chain_id: u64,
    actor: Option<&Actor>,
) -> Result<Markers, ApiError> {
    let mut markers = public_markers(state, chain_id);
    if let (Some(accounts), Some(actor)) = (state.accounts(), actor) {
        let registry = &accounts.registry;
        markers.push(Arc::new(
            RegistryMarker::new(
                registry.attributions.clone(),
                &registry.gate,
                actor,
                chain_id,
            )
            .await?,
        ));
    }
    Ok(markers)
}

pub async fn rule_set(
    state: &AppState,
    actor: Option<&Actor>,
    id: Option<&str>,
) -> Result<UsedRules, ApiError> {
    let Some(raw) = id else {
        return Ok(UsedRules {
            id: None,
            set: RuleSet::standard(),
        });
    };
    let actor = actor.ok_or_else(|| ApiError::unauthorized("sign in to use your own rules"))?;
    let id: RuleSetId = parse_id(raw, "rule set")?;
    let stored = accounts(state)?.risk.rules.get(actor, id).await?;
    Ok(UsedRules {
        id: Some(stored.id),
        set: stored.set,
    })
}

pub fn start(
    state: &AppState,
    config: &RiskConfig,
    grid: Option<TronGridScreener>,
    client: &reqwest::Client,
) {
    let Some(accounts) = state.accounts() else {
        return;
    };
    if config.sanctions {
        tokio::spawn(sanctions(
            accounts.clone(),
            OfacList::new(client.clone()),
            time::Duration::hours(i64::try_from(config.sanctions_hours).unwrap_or(24)),
        ));
    }
    let rest = Duration::from_secs(config.freezes_minutes.saturating_mul(60));
    if config.tron_freezes
        && state.chain(Some(&tron::TRON_MAINNET.to_string())).is_some()
        && let Some(grid) = grid
    {
        tokio::spawn(freezes(
            accounts.clone(),
            Arc::new(TronFreezes::new(grid)),
            rest,
        ));
    }
    if config.ethereum_freezes
        && let Some(source) = state
            .chain(Some("1"))
            .and_then(|chain| EvmFreezes::on(1, chain.rpc_source().clone()))
    {
        tokio::spawn(freezes(accounts.clone(), Arc::new(source), rest));
    }
    if config.watch {
        tokio::spawn(watch(
            state.clone(),
            accounts.clone(),
            time::Duration::minutes(i64::try_from(config.watch_minutes).unwrap_or(10)),
        ));
    }
}

async fn sanctions(accounts: Arc<Accounts>, source: OfacList, every: time::Duration) {
    loop {
        let store = accounts.risk.listings.as_ref();
        let refreshed = match store.feeds().await {
            Ok(feeds) => feeds
                .into_iter()
                .find(|feed| feed.name == OFAC)
                .and_then(|feed| feed.refreshed_at),
            Err(error) => {
                tracing::warn!("could not read the state of the risk feeds: {error}");
                tokio::time::sleep(SANCTIONS_CHECK).await;
                continue;
            }
        };
        let now = OffsetDateTime::now_utc();
        if refreshed.is_none_or(|at| at + every <= now) {
            match refresh_sanctions(&source, store, now).await {
                Ok(count) => tracing::info!("ofac list refreshed: {count} addresses"),
                Err(error) => tracing::warn!("ofac list was not refreshed: {error}"),
            }
        }
        tokio::time::sleep(SANCTIONS_CHECK).await;
    }
}

async fn freezes(accounts: Arc<Accounts>, source: Arc<dyn FreezeSource>, every: Duration) {
    loop {
        let store = accounts.risk.listings.as_ref();
        let more = match refresh_freezes(source.as_ref(), store, FEED_PAGES).await {
            Ok(more) => more,
            Err(error) => {
                tracing::warn!("{} was not refreshed: {error}", source.name());
                false
            }
        };
        tokio::time::sleep(if more { FEED_REST } else { every }).await;
    }
}

async fn watch(state: AppState, accounts: Arc<Accounts>, every: time::Duration) {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let before = OffsetDateTime::now_utc() - every;
        let due = match accounts.risk.watch_store.due(before, WATCH_BATCH).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!("could not read the watched addresses: {error}");
                continue;
            }
        };
        for item in due {
            if let Err(error) = check(&state, &accounts, &item).await {
                tracing::warn!("could not keep what a watch saw: {error}");
            }
            tokio::time::sleep(WATCH_PAUSE).await;
        }
    }
}

async fn check(
    state: &AppState,
    accounts: &Accounts,
    due: &DueWatch,
) -> Result<(), std::io::Error> {
    let store = accounts.risk.watch_store.as_ref();
    let watch = &due.watch;
    let seen_until = due.seen_until;
    let mut problem = None;
    let mut events = Vec::new();
    let mut source = "none".to_owned();
    match state
        .chain(Some(&watch.chain_id.to_string()))
        .and_then(|chain| chain.screener())
    {
        None => problem = Some("the chain has no screener, only listings are checked".to_owned()),
        Some(screener) => {
            screener.name().clone_into(&mut source);
            match screener.activity(&watch.address, None, WATCH_EVENTS).await {
                Ok(found) => {
                    let known = i128::from(seen_until.unix_timestamp()) * 1_000;
                    if found
                        .cutoff_ms
                        .is_some_and(|cutoff| i128::from(cutoff) > known)
                    {
                        problem = Some(format!(
                            "more than {WATCH_EVENTS} movements since the last check, the older ones were not read"
                        ));
                    }
                    events = found.events;
                }
                Err(error) => problem = Some(error.to_string()),
            }
        }
    }
    let peers: Vec<_> = events
        .iter()
        .filter_map(|event| event.counterparty)
        .collect();
    let marks = public_markers(state, watch.chain_id).marks(&peers).await?;
    let mut chains = vec![watch.chain_id];
    if ChainFamily::of(watch.chain_id) != ChainFamily::Tron {
        chains.push(application::risk::listings::ANY_EVM);
    }
    let listings = accounts
        .risk
        .listings
        .listed(&chains, &[watch.address])
        .await?;
    let window = DueWatch {
        watch: watch.clone(),
        seen_until: (seen_until - WATCH_OVERLAP).max(watch.created_at),
    };
    let found = observe(&window, &source, &events, &marks, &listings);
    let newest = events
        .iter()
        .filter_map(|event| i64::try_from(event.timestamp_ms / 1_000).ok())
        .filter_map(|at| OffsetDateTime::from_unix_timestamp(at).ok())
        .max()
        .map_or(seen_until, |at| at.max(seen_until));
    store
        .checked(watch.id, newest, problem.as_deref(), &found)
        .await
}
