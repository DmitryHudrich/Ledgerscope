pub mod activity;
pub mod actor;
pub mod address;
pub mod block;
pub mod coverage;
pub mod graph;
pub mod lowlevel;
pub mod price;
pub mod receipt;
pub mod swap;
pub mod tag;
pub mod tx;
pub mod label {
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct AddressLabel {
        value: String,
        source: String,
        warning: bool,
    }

    impl AddressLabel {
        pub fn new(value: String, source: String) -> Self {
            Self {
                value,
                source,
                warning: false,
            }
        }

        pub fn warning(value: String, source: String) -> Self {
            Self {
                value,
                source,
                warning: true,
            }
        }

        pub fn is_warning(&self) -> bool {
            self.warning
        }

        pub fn value(&self) -> &str {
            &self.value
        }

        pub fn source(&self) -> &str {
            &self.source
        }
    }
}

pub use activity::{
    ActivityDirection, ActivityEvent, ActivityToken, BlockAnchor, PlacedActivity, estimate_block,
    place_activity,
};
pub use actor::{Actor, ActorHint, ActorKind, ContractKind};
pub use address::{EthAddress, EthAddressParseError};
pub use block::BlockRef;
pub use coverage::{BlockBucket, BlockRange, BlockSource, IndexCoverage};
pub use graph::{
    AssetTransfer, ContractAction, Interaction, InteractionEdge, InteractionId, InteractionKind,
    TxMeta,
};
pub use label::*;
pub use lowlevel::{LowLevelActor, LowLevelInteraction, LowLevelTarget};
pub use price::{
    Currency, DAY_SECS, Fixed, FxRate, PRICE_BUCKET_SECS, PricePoint, PricedAsset, UsdPrice,
    VALUE_DECIMALS, appraise, day_of, decimal,
};
pub use receipt::{EthLog, EthReceipt, NativeMove};
pub use swap::{PoolCandidate, PoolInfo, PoolKey, Swap, SwapExtra, SwapFamily, SwapSettlement};
pub use tag::{SourceKind, Tag, TagSource, TagSubject};
pub use tx::{EthTx, IssuedAsset, MinedTx};
