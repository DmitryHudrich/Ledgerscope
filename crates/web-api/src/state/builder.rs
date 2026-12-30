use std::sync::Arc;

use reqwest::Client;

use super::*;

pub(super) struct ChainBuilder<'a> {
    pub(super) config: &'a Config,
    pub(super) http_client: &'a Client,
    pub(super) shared: &'a SharedStorage,
    pub(super) scans: &'a Arc<ScanBoard>,
    pub(super) builds: &'a Arc<BuildBoard>,
    pub(super) etherscan: Option<&'a EtherscanKey>,
}

impl ChainBuilder<'_> {
    pub(super) fn build(
        &self,
        meta: ChainMeta,
        pool: Arc<RpcPool>,
        labels: JsonLabelProvider,
    ) -> ChainState {
        let Self {
            config,
            http_client,
            shared,
            scans,
            builds,
            etherscan: etherscan_key,
        } = *self;
        let chain_id = meta.chain_id;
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
            storage(shared, chain_id, tx_source)
        };
        let label_provider = Arc::new(labels) as Arc<dyn LabelProvider>;
        let label_provider = online_labels(config, chain_id, http_client, label_provider);

        let etherscan = etherscan(etherscan_key, &meta, http_client);
        let move_sources = move_sources(
            meta.family,
            &pool,
            rpc_source.clone(),
            archive_store.clone(),
            etherscan.clone(),
        );

        let classificator = Arc::new(
            FulliestEthTxClassificator::with_pools(
                Arc::new(ChainPoolRegistry::new(rpc_source.clone(), storage.pools)),
                wrapped_native(chain_id),
            )
            .with_native_moves(NativeMoves::of_sources(move_sources, storage.native_moves))
            .only_swap_moves(!config.graph.inner_transfers),
        );

        let actor_resolver = Arc::new(CachingActorResolver::new(
            rpc_source.clone(),
            storage.actors,
            label_provider.clone(),
        ));

        let index_repo = storage.repository.clone();
        let kept_index = storage.index.clone();
        let index = storage.index.unwrap_or_else(|| {
            Arc::new(FetchingTxIndex::new(storage.source.clone())) as Arc<dyn EthTxIndex>
        });

        let dataset = dataset::source(
            &config.indexer.aws_public,
            http_client,
            chain_id,
            archive_store.clone(),
            |upstream| stored(shared, chain_id, upstream),
        );
        let (dataset, raw_dataset) = match dataset {
            Some((dataset, raw)) => (Some(dataset), Some(raw)),
            None => (None, None),
        };
        let raw = archive_store
            .map(|store| Arc::new(RawArchive::new(raw_source, store).with_dataset(raw_dataset)));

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
        .on_chain(chain_id)
        .with_balances(rpc_source.clone())
        .with_fill(FillPlan {
            window_blocks: config.indexer.window_blocks.max(1),
            parallel_windows: config.indexer.parallel_windows,
        });
        let explorer = Arc::new(match &dataset {
            Some(dataset) => explorer.with_dataset(dataset.clone()),
            None => explorer,
        });

        let screener = screener(config, &meta, http_client, etherscan);
        let history = Arc::new(PeerHistory::new(
            kept_index,
            screener.clone(),
            rpc_source.clone(),
        ));
        ChainState {
            meta,
            explorer,
            history,
            dataset,
            rpc: rpc_source,
            index_repo,
            pool,
            screener,
            labels: label_provider,
            raw,
            survey,
        }
    }
}
