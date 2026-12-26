mod dataset;
mod networks;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::Context;

use adapters::account::{Argon2Hasher, PgAccounts, RandomTokens, SecretBox};
use adapters::eth::crossings::{EvmCrossings, TronCrossings};
use adapters::eth::{
    Chainlist, ClickhouseTxRepository, Dialect, EtherscanScreener, FleetChain, FleetControl,
    NodeHeader, NodeSurvey, PersonalNodes, PersonalProbe, RawArchive, RawSource, RedisTxCache,
    RpcFleet, RpcMonitor, RpcPool, RpcPoolConfig, RpcTxSource, TronGridScreener, TronTxSource,
    managed, networks::known_name, tron, trongrid,
};
use adapters::eth::{OnlineLabels, cryptolabel::CryptoLabelFetcher, tronscan::TronscanFetcher};
use adapters::observe::PgObservations;
use adapters::quotes::{CbrRates, CoinGeckoPrices, EcbRates, LlamaPrices};
use adapters::registry::PgRegistry;
use adapters::risk::PgRisk;
use application::account::{
    AuthService, CanvasService, CaseService, JournalStore, LabelService, RpcNodeService,
    SharedRpcNode, SharedRpcService, SharedRpcStore, TeamService, User,
};
use application::eth::{
    BuildBoard, CachingActorResolver, ChainPoolRegistry, EthExplorer, ExploreLimits,
    FetchingTxIndex, FillPlan, FxStore, JsonLabelProvider, MemoryQuotes, PriceSource, PriceStore,
    ScanBoard, StoringEthTxSource, ValuationService,
    classificator::FulliestEthTxClassificator,
    crossings::CrossingFinder,
    native_moves::NativeMoves,
    ports::{
        ActorRepository, AddressScreener, EthRpcSource, EthTxCache, EthTxIndex, EthTxRepository,
        EthTxSource, LabelProvider, NativeMoveRepository, PoolRepository,
    },
    tags::TagEngine,
    taint::wrapped_native,
};
use application::observe::{ObservationStore, TlsCorrelationConfig};
use application::registry::{
    ApiKeyService, AttributionService, CategoryService, ClaimService, ClusterService,
    EntityService, Gate, GraphEntityService, IdentityService,
};
use application::risk::{ListingStore, RuleSetService, WatchService, WatchStore};
use domain::eth::SourceKind;
use reqwest::{NoProxy, Proxy, Url};
use time::OffsetDateTime;

pub use networks::Network;

use crate::{
    auth::LoginThrottle,
    config::{AccountsConfig, Config, GraphConfig, IndexerConfig, RegistryConfig, StorageConfig},
};

const DEFAULT_NATIVE_SYMBOL: &str = "ETH";
const DEFAULT_NATIVE_DECIMALS: u8 = 18;
const TRON_NATIVE_SYMBOL: &str = "TRX";
const TRON_NATIVE_DECIMALS: u8 = 6;
const LOCAL_HOSTS: &str = "localhost,127.0.0.1,::1";

struct Storage {
    source: Arc<dyn EthTxSource>,
    index: Option<Arc<dyn EthTxIndex>>,
    actors: Option<Arc<dyn ActorRepository>>,
    pools: Option<Arc<dyn PoolRepository>>,
    native_moves: Option<Arc<dyn NativeMoveRepository>>,
    repository: Option<Arc<dyn EthTxRepository>>,
}

struct SharedStorage {
    repository: Option<ClickhouseTxRepository>,
    cache: Option<RedisTxCache>,
}

impl SharedStorage {
    fn none() -> Self {
        Self {
            repository: None,
            cache: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChainMeta {
    pub chain_id: u64,
    pub family: Family,
    pub network: Network,
    pub name: String,
    pub slug: String,
    pub native_symbol: String,
    pub native_decimals: u8,
    pub l2_of: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Evm,
    Tron,
}

impl Family {
    fn of(chain_id: u64) -> Self {
        if tron::is_tron(chain_id) {
            Self::Tron
        } else {
            Self::Evm
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Evm => "evm",
            Self::Tron => "tron",
        }
    }

    fn dialect(self) -> Dialect {
        match self {
            Self::Evm => Dialect::EvmJsonRpc,
            Self::Tron => Dialect::TronHttp,
        }
    }
}

pub struct ChainState {
    meta: ChainMeta,
    explorer: Arc<EthExplorer>,
    rpc: Arc<dyn EthRpcSource>,
    crossings: Option<Arc<dyn CrossingFinder>>,
    index_repo: Option<Arc<dyn EthTxRepository>>,
    pool: Arc<RpcPool>,
    screener: Option<Arc<dyn AddressScreener>>,
    labels: Arc<dyn LabelProvider>,
    raw: Option<Arc<RawArchive>>,
    survey: Option<Arc<NodeSurvey>>,
}

impl ChainState {
    pub fn survey(&self) -> Option<&Arc<NodeSurvey>> {
        self.survey.as_ref()
    }

    pub fn rpc_source(&self) -> &Arc<dyn EthRpcSource> {
        &self.rpc
    }

    pub fn crossings(&self) -> Option<&dyn CrossingFinder> {
        self.crossings.as_deref()
    }

    pub fn rpc(&self) -> &dyn EthRpcSource {
        self.rpc.as_ref()
    }

    pub fn raw(&self) -> Option<&Arc<RawArchive>> {
        self.raw.as_ref()
    }

    pub fn screener(&self) -> Option<&dyn AddressScreener> {
        self.screener.as_deref()
    }

    pub fn labels(&self) -> &Arc<dyn LabelProvider> {
        &self.labels
    }

    pub fn meta(&self) -> &ChainMeta {
        &self.meta
    }

    pub fn explorer(&self) -> &EthExplorer {
        &self.explorer
    }

    pub fn index_repo(&self) -> Option<&Arc<dyn EthTxRepository>> {
        self.index_repo.as_ref()
    }

    pub fn rpc_nodes(&self) -> usize {
        self.pool.len()
    }

    pub fn pool(&self) -> &RpcPool {
        &self.pool
    }

    pub async fn head_block(&self) -> Option<u64> {
        match self.rpc.head_block().await {
            Ok(head) => Some(head),
            Err(error) => {
                tracing::warn!(
                    "chain {}: the node did not tell its head block: {error}",
                    self.meta.chain_id
                );
                None
            }
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    chains: Arc<BTreeMap<u64, ChainState>>,
    default_chain: u64,
    accounts: Option<Arc<Accounts>>,
    monitor: Arc<RpcMonitor>,
    scans: Arc<ScanBoard>,
    builds: Arc<BuildBoard>,
    storage: Option<ClickhouseTxRepository>,
    started_at: OffsetDateTime,
    screener_max_events: usize,
    valuations: Option<Arc<ValuationService>>,
}

pub struct Accounts {
    pub auth: AuthService,
    pub teams: TeamService,
    pub canvases: CanvasService,
    pub cases: CaseService,
    pub journal: Arc<dyn JournalStore>,
    pub labels: LabelService,
    pub registry: Registry,
    pub api_keys: ApiKeyService,
    pub rpc_nodes: Option<RpcNodeService>,
    pub rpc_secrets: bool,
    pub shared_rpc: Option<Arc<SharedRpcService>>,
    pub observations: Option<Arc<dyn ObservationStore>>,
    pub observer_token: Option<String>,
    pub correlation: TlsCorrelationConfig,
    pub cookie_secure: bool,
    pub throttle: LoginThrottle,
    pub risk: Risk,
}

pub struct Risk {
    pub listings: Arc<dyn ListingStore>,
    pub rules: RuleSetService,
    pub watches: WatchService,
    pub watch_store: Arc<dyn WatchStore>,
}

pub struct Registry {
    pub gate: Arc<Gate>,
    pub categories: CategoryService,
    pub entities: EntityService,
    pub clusters: ClusterService,
    pub attributions: Arc<AttributionService>,
    pub identity: Arc<IdentityService>,
    pub claims: ClaimService,
    pub graph: GraphEntityService,
}

impl Registry {
    fn new(store: Arc<PgRegistry>, teams: Arc<PgAccounts>, config: &RegistryConfig) -> Self {
        let gate = Arc::new(Gate::new(teams.clone(), teams, config.curators()));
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
        let auto_accept = [
            (SourceKind::Provider, config.auto_accept.provider),
            (SourceKind::Agent, config.auto_accept.agent),
            (SourceKind::User, config.auto_accept.user),
        ]
        .into_iter()
        .filter_map(|(kind, threshold)| threshold.map(|threshold| (kind, threshold)))
        .collect();
        let graph = GraphEntityService::new(
            attributions.clone(),
            store.clone(),
            store.clone(),
            gate.clone(),
        );
        Self {
            categories: CategoryService::new(store.clone(), gate.clone()),
            entities: EntityService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                store.clone(),
                gate.clone(),
            ),
            clusters: ClusterService::new(store.clone(), gate.clone()),
            claims: ClaimService::new(
                store,
                attributions.clone(),
                identity.clone(),
                gate.clone(),
                auto_accept,
            ),
            graph,
            gate,
            attributions,
            identity,
        }
    }
}

impl AppState {
    pub async fn from_config(config: &Config) -> anyhow::Result<Self> {
        let proxy = config.proxy.trim();
        let proxy_url = (!proxy.is_empty()).then(|| proxy.to_owned());
        let http_client = get_http_client(proxy_url, &config.no_proxy)?;

        let chainlist = chainlist(config, &http_client).await?;
        let plans = networks::plan(config, chainlist.as_deref(), &http_client).await;

        let store = connect_store(&config.accounts).await;
        let mut kept: BTreeMap<u64, Vec<SharedRpcNode>> = BTreeMap::new();
        if let Some(store) = &store {
            match SharedRpcStore::list(store.as_ref(), None).await {
                Ok(nodes) => {
                    for node in nodes {
                        kept.entry(node.chain_id).or_default().push(node);
                    }
                }
                Err(error) => tracing::warn!("going on without the stored rpc nodes: {error}"),
            }
        }

        let mut searched: BTreeSet<u64> = BTreeSet::new();
        if let Some(store) = &store {
            match SharedRpcStore::discovered(store.as_ref()).await {
                Ok(chains) => searched.extend(chains),
                Err(error) => tracing::warn!("could not read the searched chains: {error}"),
            }
        }

        let mut fleet_chains = Vec::new();
        let mut metas = Vec::new();
        for (chain_id, plan) in &plans {
            let chain_id = *chain_id;
            let Some(pool) = pool_config(config, chainlist.as_deref(), chain_id, plan)? else {
                continue;
            };

            fleet_chains.push(FleetChain {
                pool,
                eager: config.configured(chain_id) || plan.network == Network::Devnet,
                discovered: searched.contains(&chain_id),
                managed: managed(kept.get(&chain_id).map_or(&[][..], Vec::as_slice)),
            });
            metas.push(meta(config, chainlist.as_deref(), chain_id, plan));
        }

        let fleet = RpcFleet::start(
            http_client.clone(),
            chainlist,
            fleet_chains,
            Duration::from_secs(config.rpc.rescan_interval_secs()),
        )
        .await;

        let default_chain = config.chains.default;
        anyhow::ensure!(
            fleet
                .pool(default_chain)
                .is_some_and(|pool| !pool.is_empty()),
            "no rpc node of the default chain {default_chain} answered"
        );

        let shared = shared_storage(&config.storage).await?;
        let mut labels = labels(config, &metas)?;

        let monitor = Arc::new(RpcMonitor::default());
        let scans = Arc::new(ScanBoard::default());
        let builds = Arc::new(BuildBoard::default());

        let mut chains = BTreeMap::new();
        for meta in metas {
            let chain_id = meta.chain_id;
            let pool = fleet
                .pool(chain_id)
                .expect("every chain got a pool in the fleet");
            pool.watch(monitor.clone());
            let archive_store = shared
                .repository
                .as_ref()
                .filter(|_| meta.network != Network::Devnet)
                .map(|repository| repository.for_chain(chain_id));
            let (tx_source, rpc_source, raw_source) = sources(
                meta.family,
                pool.clone(),
                &config.indexer,
                archive_store.clone(),
            );
            let survey = archive_store
                .clone()
                .map(|store| Arc::new(NodeSurvey::new(pool.clone(), store)));
            let storage = if meta.network == Network::Devnet {
                storage(&SharedStorage::none(), chain_id, tx_source)
            } else {
                storage(&shared, chain_id, tx_source)
            };
            let label_provider = Arc::new(
                labels
                    .remove(&chain_id)
                    .unwrap_or_else(JsonLabelProvider::empty),
            ) as Arc<dyn LabelProvider>;
            let label_provider = online_labels(config, chain_id, &http_client, label_provider);

            let classificator = Arc::new(
                FulliestEthTxClassificator::with_pools(
                    Arc::new(ChainPoolRegistry::new(rpc_source.clone(), storage.pools)),
                    wrapped_native(chain_id),
                )
                .with_native_moves(NativeMoves::new(rpc_source.clone(), storage.native_moves))
                .only_swap_moves(!config.graph.inner_transfers),
            );

            let actor_resolver = Arc::new(CachingActorResolver::new(
                rpc_source.clone(),
                storage.actors,
                label_provider.clone(),
            ));

            let index_repo = storage.repository.clone();
            let index = storage.index.unwrap_or_else(|| {
                Arc::new(FetchingTxIndex::new(storage.source.clone())) as Arc<dyn EthTxIndex>
            });

            let dataset = dataset::source(
                &config.indexer.aws_public,
                &http_client,
                chain_id,
                archive_store.clone(),
                |upstream| stored(&shared, chain_id, upstream),
            );
            let (dataset, raw_dataset) = match dataset {
                Some((dataset, raw)) => (Some(dataset), Some(raw)),
                None => (None, None),
            };
            let raw = archive_store.map(|store| {
                Arc::new(RawArchive::new(raw_source, store).with_dataset(raw_dataset))
            });

            let explorer = EthExplorer::new(
                index,
                storage.source,
                classificator.clone(),
                actor_resolver,
                label_provider.clone(),
                limits(&config.graph),
            )
            .with_tagger(Arc::new(TagEngine::of_chain(chain_id)))
            .with_scans(scans.for_chain(chain_id))
            .with_builds(builds.for_chain(chain_id))
            .with_balances(rpc_source.clone())
            .with_fill(FillPlan {
                window_blocks: config.indexer.window_blocks.max(1),
                parallel_windows: config.indexer.parallel_windows,
            });
            let explorer = Arc::new(match dataset {
                Some(dataset) => explorer.with_dataset(dataset),
                None => explorer,
            });

            let screener = screener(config, &meta, &http_client);
            chains.insert(
                chain_id,
                ChainState {
                    meta,
                    explorer,
                    crossings: crossings(config, chain_id, &http_client, &rpc_source),
                    rpc: rpc_source,
                    index_repo,
                    pool,
                    screener,
                    labels: label_provider,
                    raw,
                    survey,
                },
            );
        }

        tracing::info!(
            "serving {} chains, {default_chain} by default",
            chains.len()
        );

        let state = Self {
            chains: Arc::new(chains),
            default_chain,
            accounts: {
                let accounts = accounts(&config.accounts, store, &fleet, &http_client).await;
                if let Some(service) = accounts
                    .as_ref()
                    .and_then(|accounts| accounts.shared_rpc.as_ref())
                {
                    seed_discovered(service, &fleet, config.chains.default, &kept, &searched);
                }
                accounts
            },
            monitor,
            scans,
            builds,
            storage: shared.repository.clone(),
            started_at: OffsetDateTime::now_utc(),
            screener_max_events: config.screener.max_events,
            valuations: valuations(config, &http_client, shared.repository.as_ref()),
        };
        crate::risk::start(
            &state,
            &config.risk,
            tron_grid(config, tron::TRON_MAINNET, &http_client),
            &http_client,
        );
        Ok(state)
    }

    pub fn valuations(&self) -> Option<&ValuationService> {
        self.valuations.as_deref()
    }

    pub fn screener_max_events(&self) -> usize {
        self.screener_max_events
    }

    pub fn accounts(&self) -> Option<&Arc<Accounts>> {
        self.accounts.as_ref()
    }

    pub async fn personal_rpc(&self, user: Option<&User>) -> PersonalNodes {
        let (Some(service), Some(user)) = (
            self.accounts
                .as_ref()
                .and_then(|accounts| accounts.rpc_nodes.as_ref()),
            user,
        ) else {
            return PersonalNodes::default();
        };
        match service.by_chain(user).await {
            Ok(urls) => PersonalNodes::new(urls),
            Err(error) => {
                tracing::warn!("going on without the personal rpc nodes: {error}");
                PersonalNodes::default()
            }
        }
    }

    pub fn monitor(&self) -> &RpcMonitor {
        &self.monitor
    }

    pub fn scans(&self) -> &ScanBoard {
        &self.scans
    }

    pub fn builds(&self) -> &BuildBoard {
        &self.builds
    }

    pub fn storage(&self) -> Option<&ClickhouseTxRepository> {
        self.storage.as_ref()
    }

    pub fn started_at(&self) -> OffsetDateTime {
        self.started_at
    }

    pub fn default_chain(&self) -> u64 {
        self.default_chain
    }

    pub fn chains(&self) -> impl Iterator<Item = &ChainState> {
        self.chains.values()
    }

    pub fn chain(&self, selector: Option<&str>) -> Option<&ChainState> {
        let Some(selector) = selector
            .map(str::trim)
            .filter(|selector| !selector.is_empty())
        else {
            return self.chains.get(&self.default_chain);
        };

        if let Ok(chain_id) = selector.parse::<u64>() {
            return self.chains.get(&chain_id);
        }

        let slug = adapters::eth::chainlist::slugify(selector);
        self.chains.values().find(|chain| chain.meta.slug == slug)
    }
}

const CHAINLIST_CACHE: &str = "cache/chainlist.json";

async fn chainlist(
    config: &Config,
    http_client: &reqwest::Client,
) -> anyhow::Result<Option<Arc<Chainlist>>> {
    if !config.needs_chainlist() {
        return Ok(None);
    }

    let url = Url::parse(config.rpc.chainlist_url()).with_context(|| {
        format!(
            "rpc.chainlist_url is not a valid URL: {}",
            config.rpc.chainlist_url()
        )
    })?;

    let cache = std::path::PathBuf::from(CHAINLIST_CACHE);
    match Chainlist::load(http_client.clone(), url, Some(cache)).await {
        Ok(chainlist) => Ok(Some(chainlist)),
        Err(error) => {
            tracing::warn!("going on without chainlist: {error}");
            Ok(None)
        }
    }
}

fn valuations(
    config: &Config,
    http_client: &reqwest::Client,
    repository: Option<&ClickhouseTxRepository>,
) -> Option<Arc<ValuationService>> {
    if !config.prices.enabled {
        tracing::info!("prices.enabled is off, amounts are shown in tokens only");
        return None;
    }

    let mut sources: Vec<Arc<dyn PriceSource>> =
        vec![Arc::new(LlamaPrices::new(http_client.clone()))];
    if let Some(gecko) = CoinGeckoPrices::new(http_client.clone(), &config.prices.coingecko_api_key)
    {
        sources.push(Arc::new(gecko));
    }
    let (prices, rates): (Arc<dyn PriceStore>, Arc<dyn FxStore>) = match repository {
        Some(repository) => {
            let repository = Arc::new(repository.clone());
            (repository.clone(), repository)
        }
        None => {
            let memory = Arc::new(MemoryQuotes::default());
            (memory.clone(), memory)
        }
    };

    Some(Arc::new(ValuationService::new(
        sources,
        prices,
        vec![
            Arc::new(EcbRates::new(http_client.clone())),
            Arc::new(CbrRates::new(http_client.clone())),
        ],
        rates,
        config.prices.min_confidence_percent * 100,
    )))
}

fn screener(
    config: &Config,
    meta: &ChainMeta,
    http_client: &reqwest::Client,
) -> Option<Arc<dyn AddressScreener>> {
    if !config.screener.enabled || meta.network == Network::Devnet {
        return None;
    }
    if meta.family == Family::Evm {
        return EtherscanScreener::new(
            http_client.clone(),
            meta.chain_id,
            config.screener.etherscan_api_key.clone(),
        )
        .map(|screener| Arc::new(screener) as Arc<dyn AddressScreener>);
    }
    tron_grid(config, meta.chain_id, http_client)
        .map(|screener| Arc::new(screener) as Arc<dyn AddressScreener>)
}

fn tron_grid(
    config: &Config,
    chain_id: u64,
    http_client: &reqwest::Client,
) -> Option<TronGridScreener> {
    let base = trongrid::base_url(chain_id)?;
    let key = config.screener.trongrid_api_key.trim();
    Some(TronGridScreener::new(
        http_client.clone(),
        base,
        (!key.is_empty()).then(|| key.to_owned()),
    ))
}

fn crossings(
    config: &Config,
    chain_id: u64,
    http_client: &reqwest::Client,
    rpc: &Arc<dyn EthRpcSource>,
) -> Option<Arc<dyn CrossingFinder>> {
    if tron::is_tron(chain_id) {
        if chain_id != tron::TRON_MAINNET || !config.screener.enabled {
            return None;
        }
        return tron_grid(config, chain_id, http_client)
            .map(|grid| Arc::new(TronCrossings::new(grid)) as Arc<dyn CrossingFinder>);
    }
    Some(Arc::new(EvmCrossings::new(rpc.clone())))
}

fn sources(
    family: Family,
    pool: Arc<RpcPool>,
    indexer: &IndexerConfig,
    archive: Option<ClickhouseTxRepository>,
) -> (
    Arc<dyn EthTxSource>,
    Arc<dyn EthRpcSource>,
    Arc<dyn RawSource>,
) {
    match family {
        Family::Evm => {
            let source = Arc::new(
                RpcTxSource::new(pool)
                    .with_batch_blocks(indexer.batch_blocks)
                    .with_archive(archive),
            );
            (source.clone(), source.clone(), source)
        }
        Family::Tron => {
            let source = Arc::new(TronTxSource::new(pool).with_archive(archive));
            (source.clone(), source.clone(), source)
        }
    }
}

fn pool_config(
    config: &Config,
    chainlist: Option<&Chainlist>,
    chain_id: u64,
    plan: &networks::Plan,
) -> anyhow::Result<Option<RpcPoolConfig>> {
    let rpc = config.chain_rpc(chain_id);
    let family = plan.family;
    let devnet = plan.network == Network::Devnet;
    let seeds = match (devnet, family) {
        (true, _) => Vec::new(),
        (false, Family::Evm) => adapters::eth::networks::public_nodes(chain_id),
        (false, Family::Tron) => tron::public_nodes(chain_id),
    };
    let listed = chainlist
        .filter(|_| !devnet)
        .map_or(0, |chainlist| chainlist.rpc_urls(chain_id).len());
    let public = rpc.chainlist && !devnet && listed + seeds.len() > 0;

    if rpc.own.is_empty() && plan.own.is_empty() && !public {
        anyhow::ensure!(
            chain_id != config.chains.default,
            "the default chain {chain_id} has no rpc to talk to"
        );
        tracing::warn!("chain {chain_id} has no rpc to talk to, leaving it out");
        return Ok(None);
    }

    let own = rpc
        .own
        .iter()
        .map(|url| {
            Url::parse(url)
                .with_context(|| format!("chain {chain_id} has an invalid rpc URL: {url}"))
        })
        .chain(plan.own.iter().cloned().map(Ok))
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(Some(RpcPoolConfig {
        chain_id,
        dialect: family.dialect(),
        rps: rpc.rps,
        own,
        seeds,
        exclude: rpc.exclude,
        max_public: if public { rpc.chainlist_max_nodes } else { 0 },
        headers: node_headers(config, chain_id, family),
    }))
}

fn node_headers(config: &Config, chain_id: u64, family: Family) -> Vec<NodeHeader> {
    let own = config.screener.trongrid_rpc_api_key.trim();
    let key = if own.is_empty() {
        config.screener.trongrid_api_key.trim()
    } else {
        own
    };
    if family != Family::Tron || key.is_empty() {
        return Vec::new();
    }
    trongrid::base_url(chain_id)
        .as_ref()
        .and_then(Url::host_str)
        .and_then(|host| NodeHeader::secret(host, trongrid::API_KEY_HEADER, key))
        .into_iter()
        .collect()
}

fn meta(
    config: &Config,
    chainlist: Option<&Chainlist>,
    chain_id: u64,
    plan: &networks::Plan,
) -> ChainMeta {
    let network = config.network(chain_id);
    let listed = chainlist
        .filter(|_| plan.network != Network::Devnet)
        .and_then(|chainlist| chainlist.chain(chain_id));
    let fallback_name = plan
        .name
        .clone()
        .or_else(|| known_name(chain_id).map(str::to_owned));
    let pick = |own: Option<&String>, listed: Option<&String>| {
        own.or(listed)
            .filter(|value| !value.trim().is_empty())
            .cloned()
    };

    let name = pick(
        network.and_then(|network| network.name.as_ref()),
        listed.as_ref().map(|chain| &chain.name),
    )
    .or_else(|| fallback_name.clone())
    .unwrap_or_else(|| format!("Chain {chain_id}"));

    let slug = pick(
        network.and_then(|network| network.slug.as_ref()),
        listed.as_ref().map(|chain| &chain.slug),
    )
    .or(fallback_name)
    .map(|slug| adapters::eth::chainlist::slugify(&slug))
    .unwrap_or_else(|| chain_id.to_string());

    let family = plan.family;
    let (fallback_symbol, fallback_decimals) = match family {
        Family::Evm => (DEFAULT_NATIVE_SYMBOL, DEFAULT_NATIVE_DECIMALS),
        Family::Tron => (TRON_NATIVE_SYMBOL, TRON_NATIVE_DECIMALS),
    };

    let native_symbol = pick(
        network.and_then(|network| network.native_symbol.as_ref()),
        listed.as_ref().map(|chain| &chain.native_symbol),
    )
    .unwrap_or_else(|| fallback_symbol.to_owned());

    let native_decimals = network
        .and_then(|network| network.native_decimals)
        .or(listed.as_ref().map(|chain| chain.native_decimals))
        .unwrap_or(fallback_decimals);

    let l2_of = listed.as_ref().and_then(|chain| chain.l2_of);

    ChainMeta {
        chain_id,
        family,
        network: plan.network,
        name,
        slug,
        native_symbol,
        native_decimals,
        l2_of,
    }
}

const DEFAULT_LABEL_RPS: u32 = 2;
const TRONSCAN_LABELS_CACHE: &str = "cache/labels/tronscan.json";
const CRYPTOLABEL_LABELS_CACHE: &str = "cache/labels/cryptolabel";

fn labels(
    config: &Config,
    metas: &[ChainMeta],
) -> anyhow::Result<std::collections::HashMap<u64, JsonLabelProvider>> {
    let path = config.labels.etherscan_json_path.trim();
    if path.is_empty() {
        tracing::info!("labels.etherscan_json_path is empty, running without labels");
        return Ok(Default::default());
    }

    let chain_ids: Vec<u64> = metas.iter().map(|meta| meta.chain_id).collect();
    JsonLabelProvider::read_chains(Path::new(path), &chain_ids)
        .with_context(|| format!("failed to read the labels from {path}"))
}

fn online_labels(
    config: &Config,
    chain_id: u64,
    http_client: &reqwest::Client,
    base: Arc<dyn LabelProvider>,
) -> Arc<dyn LabelProvider> {
    let mut provider = base;

    if adapters::eth::tronscan::serves(chain_id)
        && let Some(fetcher) =
            TronscanFetcher::new(http_client.clone(), &config.labels.tronscan_api_key)
    {
        let rps = config.labels.tronscan_rps.unwrap_or(DEFAULT_LABEL_RPS);
        tracing::info!(
            "labels of chain {chain_id} come from tronscan at {rps} requests per second"
        );
        let online = OnlineLabels::new(
            Arc::new(fetcher),
            rps,
            Some(PathBuf::from(TRONSCAN_LABELS_CACHE)),
            provider,
        );
        let outdated = online.refresh_outdated();
        if outdated > 0 {
            tracing::info!("asking tronscan again about {outdated} addresses");
        }
        provider = Arc::new(online);
    }

    if let Some(fetcher) = CryptoLabelFetcher::new(
        http_client.clone(),
        &config.labels.cryptolabel_api_key,
        chain_id,
    ) {
        let rps = config.labels.cryptolabel_rps.unwrap_or(DEFAULT_LABEL_RPS);
        tracing::info!(
            "labels of chain {chain_id} come from cryptolabel at {rps} requests per second"
        );
        provider = Arc::new(OnlineLabels::new(
            Arc::new(fetcher),
            rps,
            Some(PathBuf::from(format!(
                "{CRYPTOLABEL_LABELS_CACHE}-{chain_id}.json"
            ))),
            provider,
        ));
    }

    provider
}

async fn connect_store(config: &AccountsConfig) -> Option<Arc<PgAccounts>> {
    if !config.enabled {
        tracing::info!("accounts.enabled is off, running without accounts");
        return None;
    }

    let secrets = if config.rpc_secrets_key.is_empty() {
        tracing::info!("RPC_SECRETS_KEY is not set, rpc nodes cannot carry custom headers");
        None
    } else {
        match SecretBox::from_text(config.rpc_secrets_key.expose()) {
            Ok(secrets) => Some(secrets),
            Err(error) => {
                tracing::error!("running without accounts, {error}");
                return None;
            }
        }
    };

    let store = match PgAccounts::connect(&config.postgres_url, config.max_connections).await {
        Ok(store) => Arc::new(store.with_secrets(secrets)),
        Err(error) => {
            tracing::warn!("running without accounts, postgres is not available: {error}");
            return None;
        }
    };
    if let Err(error) = store.migrate().await {
        tracing::warn!("running without accounts: {error}");
        return None;
    }
    match store.seal_existing().await {
        Ok(0) => {}
        Ok(sealed) => tracing::info!("encrypted the URLs of {sealed} stored rpc nodes"),
        Err(error) => tracing::warn!("could not encrypt the stored rpc nodes: {error}"),
    }
    Some(store)
}

fn seed_discovered(
    service: &Arc<SharedRpcService>,
    fleet: &Arc<RpcFleet>,
    reference: u64,
    kept: &BTreeMap<u64, Vec<SharedRpcNode>>,
    searched: &BTreeSet<u64>,
) {
    for pool in fleet.pools() {
        let chain_id = pool.chain_id();
        if searched.contains(&chain_id)
            || kept.get(&chain_id).is_some_and(|nodes| !nodes.is_empty())
        {
            continue;
        }
        let pool = pool.clone();
        let reference = fleet.pool(reference);
        let service = Arc::clone(service);
        tokio::spawn(async move {
            for _ in 0..720 {
                if pool.scanned() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            let urls: Vec<String> = pool
                .public_urls()
                .iter()
                .map(|url| url.as_str().trim_end_matches('/').to_owned())
                .collect();
            if urls.is_empty() {
                if pool.scanned()
                    && reference.is_some_and(|reference| !reference.is_empty())
                    && let Err(error) = service.mark_discovered(chain_id).await
                {
                    tracing::warn!("could not remember the searched chain {chain_id}: {error}");
                }
                return;
            }
            match service.seed(chain_id, urls).await {
                Ok(0) => {}
                Ok(count) => {
                    tracing::info!(
                        "chain {chain_id}: kept {count} discovered rpc nodes, the network is not asked next start"
                    );
                    match service.list(Some(chain_id)).await {
                        Ok(nodes) => pool.set_managed(managed(&nodes)),
                        Err(error) => {
                            tracing::warn!("could not reload the kept rpc nodes: {error}")
                        }
                    }
                }
                Err(error) => tracing::warn!("could not keep the discovered rpc nodes: {error}"),
            }
        });
    }
}

async fn accounts(
    config: &AccountsConfig,
    store: Option<Arc<PgAccounts>>,
    fleet: &Arc<RpcFleet>,
    http_client: &reqwest::Client,
) -> Option<Arc<Accounts>> {
    let store = store?;

    let observer = &config.observer;
    let observations = observer
        .enabled
        .then(|| Arc::new(PgObservations::new(store.pool().clone())) as Arc<dyn ObservationStore>);
    let observer_token = observer
        .enabled
        .then(|| observer.token.trim().to_owned())
        .filter(|token| !token.is_empty());
    if observer.enabled && observer_token.is_none() {
        tracing::warn!("accounts.observer.enabled is on but the token is empty, ingest is closed");
    }

    let tokens = Arc::new(RandomTokens);
    let registry_store = Arc::new(PgRegistry::new(store.pool().clone()));
    let registry = Registry::new(registry_store.clone(), store.clone(), &config.registry);
    let gate = registry.gate.clone();
    let risk_store = Arc::new(PgRisk::new(store.pool().clone()));
    let accounts = Arc::new(Accounts {
        risk: Risk {
            listings: risk_store.clone(),
            rules: RuleSetService::new(risk_store.clone(), gate.clone()),
            watches: WatchService::new(risk_store.clone()),
            watch_store: risk_store,
        },
        registry,
        api_keys: ApiKeyService::new(registry_store, tokens.clone(), config.registry.max_api_keys),
        auth: AuthService::new(
            store.clone(),
            store.clone(),
            Arc::new(Argon2Hasher),
            tokens.clone(),
            time::Duration::days(i64::from(config.session_ttl_days)),
            config.registration,
        ),
        teams: TeamService::new(store.clone(), store.clone()),
        cases: CaseService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
        ),
        journal: store.clone(),
        canvases: CanvasService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            tokens,
            config.max_canvas_bytes,
        ),
        labels: LabelService::new(store.clone(), gate),
        rpc_secrets: !config.rpc_secrets_key.is_empty(),
        shared_rpc: Some(Arc::new(SharedRpcService::new(
            store.clone(),
            Arc::new(PersonalProbe::new(fleet.clone(), http_client.clone(), true)),
            Arc::new(FleetControl::new(fleet.clone())),
        ))),
        rpc_nodes: config.personal_rpc.enabled.then(|| {
            RpcNodeService::new(
                store,
                Arc::new(PersonalProbe::new(
                    fleet.clone(),
                    http_client.clone(),
                    config.personal_rpc.allow_private_hosts,
                )),
                config.personal_rpc.max_nodes_per_chain,
            )
        }),
        observations,
        observer_token,
        correlation: TlsCorrelationConfig {
            window_secs: observer.window_secs,
            skew_secs: observer.skew_secs,
        },
        cookie_secure: config.cookie_secure,
        throttle: LoginThrottle::default(),
    });

    let sweeper = accounts.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            match sweeper.auth.purge_expired().await {
                Ok(0) => {}
                Ok(purged) => tracing::info!("purged {purged} expired sessions"),
                Err(error) => tracing::warn!("could not purge expired sessions: {error}"),
            }
        }
    });

    tracing::info!(
        "accounts are on, registration is {}",
        if config.registration {
            "open"
        } else {
            "closed"
        }
    );
    Some(accounts)
}

fn limits(graph: &GraphConfig) -> ExploreLimits {
    ExploreLimits {
        max_roots: graph.max_roots,
        max_depth: graph.max_depth,
        max_nodes: graph.max_nodes,
        max_edges: graph.max_edges,
        max_blocks: graph.max_blocks,
    }
}

async fn shared_storage(storage: &StorageConfig) -> anyhow::Result<SharedStorage> {
    if !storage.persist_txs {
        tracing::info!("storage.persist_txs is off, every request goes to the rpc");
        return Ok(SharedStorage::none());
    }

    let clickhouse = &storage.clickhouse;
    let url = Url::parse(&clickhouse.url).with_context(|| {
        format!(
            "storage.clickhouse.url is not a valid URL: {}",
            clickhouse.url
        )
    })?;

    let repository = ClickhouseTxRepository::new(
        reqwest::Client::new(),
        url,
        clickhouse.database.clone(),
        clickhouse.user.clone(),
        clickhouse.password.clone(),
    );

    repository
        .ensure_schema()
        .await
        .context("failed to prepare the clickhouse schema")?;

    Ok(SharedStorage {
        repository: Some(repository),
        cache: tx_cache(&storage.redis.url).await,
    })
}

fn stored(
    shared: &SharedStorage,
    chain_id: u64,
    upstream: Arc<dyn EthTxSource>,
) -> Option<StoringEthTxSource> {
    let repository = shared.repository.as_ref()?.for_chain(chain_id);
    let cache = shared
        .cache
        .as_ref()
        .map(|cache| Arc::new(cache.for_chain(chain_id)) as Arc<dyn EthTxCache>);
    Some(StoringEthTxSource::new(
        upstream,
        Arc::new(repository),
        cache,
    ))
}

fn storage(shared: &SharedStorage, chain_id: u64, upstream: Arc<dyn EthTxSource>) -> Storage {
    let Some(repository) = &shared.repository else {
        return Storage {
            source: upstream,
            index: None,
            actors: None,
            pools: None,
            native_moves: None,
            repository: None,
        };
    };

    let repository = Arc::new(repository.for_chain(chain_id));
    let cache = shared
        .cache
        .as_ref()
        .map(|cache| Arc::new(cache.for_chain(chain_id)) as Arc<dyn EthTxCache>);

    Storage {
        source: Arc::new(StoringEthTxSource::new(upstream, repository.clone(), cache)),
        index: Some(repository.clone() as Arc<dyn EthTxIndex>),
        repository: Some(repository.clone() as Arc<dyn EthTxRepository>),
        actors: Some(repository.clone() as Arc<dyn ActorRepository>),
        pools: Some(repository.clone() as Arc<dyn PoolRepository>),
        native_moves: Some(repository as Arc<dyn NativeMoveRepository>),
    }
}

async fn tx_cache(url: &str) -> Option<RedisTxCache> {
    if url.is_empty() {
        tracing::info!("storage.redis.url is empty, running without a cache");
        return None;
    }

    match RedisTxCache::connect(url).await {
        Ok(cache) => Some(cache),
        Err(error) => {
            tracing::warn!("running without a cache, redis is not available: {error}");
            None
        }
    }
}

fn get_http_client(proxy_url: Option<String>, no_proxy: &str) -> anyhow::Result<reqwest::Client> {
    let mut client = reqwest::ClientBuilder::new();

    if let Some(proxy_url) = proxy_url {
        tracing::info!(
            "every outgoing request goes through the proxy, except {LOCAL_HOSTS},{no_proxy}"
        );
        client = client.proxy(
            Proxy::all(&proxy_url)
                .with_context(|| format!("proxy is not a valid proxy URL: {}", proxy_url))?
                .no_proxy(NoProxy::from_string(&format!("{LOCAL_HOSTS},{no_proxy}"))),
        );
    }

    client.build().context("failed to build the HTTP client")
}
