pub mod actor;
pub mod build;
pub mod classificator;
pub mod explorer;
pub mod exposure;
pub mod flows;
pub mod index;
pub mod jobs;
pub mod logs;
pub mod lowlevel;
pub mod marks;
pub mod methods;
pub mod native_moves;
pub mod ports;
pub mod registry;
pub mod rules;
pub mod scan;
pub mod screener;
pub mod settlement;
pub mod store;
pub mod swaps;
pub mod tags;
pub mod valuation;
pub mod etherscan_json_labels {
    use std::{collections::HashMap, io, path::Path, str::FromStr};

    use domain::eth::{AddressLabel, EthAddress};
    use serde::Deserialize;

    use crate::eth::{LabelProvider, ProviderInfo, StoredLabel};

    const SOURCE: &str = "etherscan-json";

    #[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DeserializedLabel {
        address: String,
        chain_id: u64,
        label: Option<String>,
        name_tag: Option<String>,
    }

    pub struct JsonLabelProvider {
        data: HashMap<EthAddress, Vec<AddressLabel>>,
    }

    impl JsonLabelProvider {
        pub fn read_all(path: &Path, chain_id: u64) -> Result<Self, io::Error> {
            let mut chains = Self::read_chains(path, &[chain_id])?;
            Ok(chains.remove(&chain_id).unwrap_or_else(Self::empty))
        }

        pub fn read_chains(
            path: &Path,
            chain_ids: &[u64],
        ) -> Result<HashMap<u64, Self>, io::Error> {
            tracing::info!("begin read labels from '{}'", path.display());
            let all_labels = std::fs::read_to_string(path)?;
            let deserialized: Vec<DeserializedLabel> =
                serde_json::from_str(&all_labels).map_err(|error| {
                    io::Error::other(format!("{} is not a label file: {error}", path.display()))
                })?;

            let mut chains: HashMap<u64, HashMap<EthAddress, Vec<AddressLabel>>> = chain_ids
                .iter()
                .map(|&chain_id| (chain_id, HashMap::new()))
                .collect();
            let mut skipped = 0usize;
            for entry in deserialized {
                let Some(data) = chains.get_mut(&entry.chain_id) else {
                    continue;
                };

                let Ok(address) = EthAddress::from_str(&entry.address) else {
                    skipped += 1;
                    continue;
                };

                let labels = data.entry(address).or_default();
                for value in [entry.name_tag, entry.label].into_iter().flatten() {
                    if value.is_empty() {
                        continue;
                    }

                    let label = AddressLabel::new(value, SOURCE.to_owned());
                    if !labels.contains(&label) {
                        labels.push(label);
                    }
                }
            }

            if skipped > 0 {
                tracing::warn!("{skipped} labels have an unreadable address and were dropped");
            }

            Ok(chains
                .into_iter()
                .map(|(chain_id, data)| {
                    if !data.is_empty() {
                        tracing::info!(
                            "read labels for {} addresses of chain {chain_id}",
                            data.len()
                        );
                    }
                    (chain_id, Self { data })
                })
                .collect())
        }

        pub fn empty() -> Self {
            Self {
                data: HashMap::new(),
            }
        }
    }

    #[async_trait::async_trait]
    impl LabelProvider for JsonLabelProvider {
        fn source(&self) -> &str {
            SOURCE
        }

        async fn fetch_labels_for(
            &self,
            addresses: &[EthAddress],
        ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, io::Error> {
            Ok(addresses
                .iter()
                .map(|address| {
                    (
                        *address,
                        self.data.get(address).cloned().unwrap_or_default(),
                    )
                })
                .collect())
        }

        fn providers(&self) -> Vec<ProviderInfo> {
            vec![ProviderInfo {
                name: SOURCE.to_owned(),
                refetchable: false,
            }]
        }

        fn stored(&self) -> Vec<StoredLabel> {
            self.data
                .iter()
                .flat_map(|(address, labels)| {
                    labels.iter().map(|label| StoredLabel {
                        address: *address,
                        value: label.value().to_owned(),
                        source: label.source().to_owned(),
                        warning: label.is_warning(),
                        fetched_at: None,
                    })
                })
                .collect()
        }
    }
}

pub use actor::CachingActorResolver;
pub use build::{BuildBoard, BuildJob, BuildObserver, BuildStage, NoBuilds};
pub use etherscan_json_labels::JsonLabelProvider;
pub use explorer::{
    Across, AddressGraph, ChainGraph, EthExplorer, Exploration, ExploreError, ExploreLimits,
    ExploreRequest, ExploreScope, FillPlan, GraphNode, GraphRoot, MAX_ORIGINS, PeerChain, RpcPlan,
    SourceChoice, SpanChoice, TaintGraph, TraceDirection, TraceRequest,
};
pub use index::FetchingTxIndex;
pub use lowlevel::{LowLevelGraph, LowLevelNode};
pub use ports::{
    ActorRepository, ActorResolver, AddressScreener, EthRpcSource, EthTxCache, EthTxIndex,
    EthTxRepository, EthTxSource, FetchRequest, LabelProvider, PoolRegistry, PoolRepository,
    ProviderInfo, QueueControl, RefetchError, RefetchProgress, ScreenedActivity, ScreenerError,
    StoredLabel,
};
pub use registry::ChainPoolRegistry;
pub use scan::{NoScans, ScanBoard, ScanJob, ScanObserver, Transfer, report_transfer};
pub use screener::{ActivityReport, screen_activity};
pub use store::StoringEthTxSource;
pub use valuation::{
    Appraisal, FxSource, FxStore, MemoryQuotes, PriceAnswer, PriceSource, PriceStore, Quote,
    StoredPrice, ValuationError, ValuationService, ValueBasis, ValueGap, ValueItem, ValueRequest,
    Valued,
};
