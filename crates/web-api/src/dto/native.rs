use std::collections::HashMap;

use alloy_primitives::hex;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::native::NativeStock;
use domain::{
    chain::{AssetKind, Bucket, ChainAsset, TxRef},
    eth::{AddressLabel, BlockRange, EthAddress},
    native::{
        EvmDetail, Memo, NativeAmount, NativeDetail, NativeGraph, NativeLink, NativeNode,
        NativeTransaction, Origin, TronDetail, Unrecognized,
    },
};

use super::{AddressLabelResponse, ChainParam, ExtraLabels, RangeResponse, labels_of};
use crate::state::ChainMeta;

pub type OwnLabels = HashMap<EthAddress, Vec<AddressLabel>>;

#[derive(Debug, Deserialize, ToSchema)]
pub struct LowLevelRequest {
    #[serde(default)]
    pub chain: Option<ChainParam>,
    pub from_block: u64,
    pub to_block: u64,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub hashes: Option<Vec<String>>,
    #[serde(default)]
    pub max_transactions: Option<usize>,
    #[serde(default)]
    pub max_nodes: Option<usize>,
}

#[derive(Serialize, ToSchema)]
pub struct LowLevelGraphResponse {
    chain_id: u64,
    family: &'static str,
    native_symbol: String,
    native_decimals: u8,
    span: RangeResponse,
    stored_blocks: u64,
    stored_transactions: u64,
    truncated: bool,
    truncated_by: Option<&'static str>,
    nodes: Vec<NativeNodeResponse>,
    transactions: Vec<NativeTransactionResponse>,
}

impl LowLevelGraphResponse {
    pub fn new(
        meta: &ChainMeta,
        span: BlockRange,
        stock: NativeStock,
        graph: &NativeGraph,
        own: &OwnLabels,
        extra: &ExtraLabels,
    ) -> Self {
        Self {
            chain_id: meta.chain_id,
            family: meta.family.as_str(),
            native_symbol: meta.native_symbol.clone(),
            native_decimals: meta.native_decimals,
            span: span.into(),
            stored_blocks: stock.blocks,
            stored_transactions: stock.transactions,
            truncated: graph.truncated().is_some(),
            truncated_by: graph.truncated().map(|limit| limit.as_str()),
            nodes: graph
                .nodes()
                .iter()
                .map(|node| NativeNodeResponse::new(node, own, extra))
                .collect(),
            transactions: graph.transactions().iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NativeNodeResponse {
    id: String,
    kind: &'static str,
    transactions: u32,
    labels: Vec<AddressLabelResponse>,
}

impl NativeNodeResponse {
    fn new(node: &NativeNode, own: &OwnLabels, extra: &ExtraLabels) -> Self {
        let labels = node
            .bucket
            .account()
            .and_then(|account| account.eth())
            .map(|address| {
                let own = own.get(&address).map(Vec::as_slice).unwrap_or_default();
                labels_of(&address, own, extra)
            })
            .unwrap_or_default();
        Self {
            id: bucket_id(&node.bucket),
            kind: match node.bucket {
                Bucket::Account(_) => "account",
                Bucket::Output { .. } => "output",
                Bucket::Bridge(_) => "bridge",
            },
            transactions: node.transactions,
            labels,
        }
    }
}

fn tx_id(tx: &TxRef) -> String {
    format!("0x{}", hex::encode(&tx.id))
}

fn bucket_id(bucket: &Bucket) -> String {
    match bucket {
        Bucket::Account(address) => format!("0x{}", hex::encode(address.account())),
        Bucket::Output { tx, index } => format!("{}:{index}", tx_id(tx)),
        Bucket::Bridge(crossing) => {
            format!("{}:0x{}", crossing.protocol, hex::encode(crossing.id))
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NativeTransactionResponse {
    tx_hash: String,
    block_number: u64,
    tx_index: u32,
    timestamp: Option<u64>,
    #[schema(example = "applied")]
    outcome: &'static str,
    operation: Option<String>,
    receipt_stored: bool,
    #[schema(example = "stored")]
    inner_calls: &'static str,
    detail: NativeDetailResponse,
    links: Vec<NativeLinkResponse>,
    unrecognized: Vec<UnrecognizedResponse>,
}

impl From<&NativeTransaction> for NativeTransactionResponse {
    fn from(found: &NativeTransaction) -> Self {
        Self {
            tx_hash: tx_id(&found.tx),
            block_number: found.place.block,
            tx_index: found.place.index,
            timestamp: found.place.timestamp,
            outcome: found.outcome.as_str(),
            operation: found.operation.clone(),
            receipt_stored: found.receipt_stored,
            inner_calls: found.inner_calls.as_str(),
            detail: (&found.detail).into(),
            links: found.links().iter().map(Into::into).collect(),
            unrecognized: found.unrecognized().iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct OriginResponse {
    #[schema(example = "log")]
    part: &'static str,
    index: Option<u32>,
    #[schema(example = "receipt.logs[0]")]
    path: String,
}

impl From<&Origin> for OriginResponse {
    fn from(origin: &Origin) -> Self {
        Self {
            part: origin.part.as_str(),
            index: origin.index,
            path: origin.path.clone(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NativeAssetResponse {
    #[schema(example = "native")]
    kind: &'static str,
    id: Option<String>,
}

impl From<&ChainAsset> for NativeAssetResponse {
    fn from(asset: &ChainAsset) -> Self {
        match &asset.kind {
            AssetKind::Native => Self {
                kind: "native",
                id: None,
            },
            AssetKind::Token(address) => Self {
                kind: "token",
                id: Some(format!("0x{}", hex::encode(address.account()))),
            },
            AssetKind::Issued(id) => Self {
                kind: "issued",
                id: Some(id.clone()),
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NativeAmountResponse {
    asset: NativeAssetResponse,
    item: Option<String>,
    amount: String,
    exact: bool,
}

impl From<&NativeAmount> for NativeAmountResponse {
    fn from(amount: &NativeAmount) -> Self {
        Self {
            asset: (&amount.asset).into(),
            item: amount.item.map(|item| item.to_string()),
            amount: amount.amount.to_string(),
            exact: amount.exact,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NativeLinkResponse {
    order: u32,
    origin: OriginResponse,
    #[schema(example = "transfer")]
    kind: &'static str,
    from: Option<String>,
    to: Option<String>,
    amount: Option<NativeAmountResponse>,
    #[schema(example = "applied")]
    outcome: &'static str,
    detail: NativeDetailResponse,
}

impl From<&NativeLink> for NativeLinkResponse {
    fn from(link: &NativeLink) -> Self {
        Self {
            order: link.order,
            origin: (&link.origin).into(),
            kind: link.kind.as_str(),
            from: link.from.as_ref().map(bucket_id),
            to: link.to.as_ref().map(bucket_id),
            amount: link.amount.as_ref().map(Into::into),
            outcome: link.outcome.as_str(),
            detail: (&link.detail).into(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct UnrecognizedResponse {
    order: u32,
    origin: OriginResponse,
    #[schema(example = "unknown_event")]
    reason: &'static str,
    field: Option<&'static str>,
    at: Option<String>,
    raw: String,
    raw_cut: bool,
}

impl From<&Unrecognized> for UnrecognizedResponse {
    fn from(found: &Unrecognized) -> Self {
        Self {
            order: found.order,
            origin: (&found.origin).into(),
            reason: found.puzzle.code(),
            field: found.puzzle.field(),
            at: found.at.as_ref().map(bucket_id),
            raw: found.raw.text.clone(),
            raw_cut: found.raw.cut,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MemoResponse {
    hex: String,
    text: Option<String>,
}

impl From<&Memo> for MemoResponse {
    fn from(memo: &Memo) -> Self {
        Self {
            hex: memo.hex.clone(),
            text: memo.text.clone(),
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NativeDetailResponse {
    EvmTransaction {
        tx_type: Option<u64>,
        nonce: Option<u64>,
        gas_limit: Option<u64>,
        gas_used: Option<u64>,
        gas_price: Option<String>,
        selector: Option<String>,
        input_bytes: u64,
        revert_reason: Option<String>,
    },
    EvmLog {
        log_index: Option<u64>,
        topic: Option<String>,
    },
    EvmInnerCall {
        call: String,
        depth: u32,
        selector: Option<String>,
        gas_used: Option<u64>,
        error: Option<String>,
    },
    TronTransaction {
        result: Option<String>,
        revert_reason: Option<String>,
        note: Option<MemoResponse>,
        fee: Option<u64>,
        fee_limit: Option<u64>,
        energy_used: Option<u64>,
        bandwidth_used: Option<u64>,
    },
    TronContract {
        contract: String,
        selector: Option<String>,
        resource: Option<String>,
        parameters: String,
        parameters_cut: bool,
    },
    TronLog {
        topic: Option<String>,
    },
    TronInnerCall {
        hash: Option<String>,
        note: Option<MemoResponse>,
        rejected: bool,
    },
}

fn selector_text(selector: &Option<[u8; 4]>) -> Option<String> {
    selector.map(|selector| format!("0x{}", hex::encode(selector)))
}

impl From<&NativeDetail> for NativeDetailResponse {
    fn from(detail: &NativeDetail) -> Self {
        match detail {
            NativeDetail::Evm(EvmDetail::Transaction(tx)) => Self::EvmTransaction {
                tx_type: tx.tx_type,
                nonce: tx.nonce,
                gas_limit: tx.gas_limit,
                gas_used: tx.gas_used,
                gas_price: tx.gas_price.map(|price| price.to_string()),
                selector: selector_text(&tx.selector),
                input_bytes: tx.input_bytes,
                revert_reason: tx.revert_reason.clone(),
            },
            NativeDetail::Evm(EvmDetail::Log { log_index, topic }) => Self::EvmLog {
                log_index: *log_index,
                topic: topic.map(|topic| topic.to_string()),
            },
            NativeDetail::Evm(EvmDetail::InnerCall {
                call,
                depth,
                selector,
                gas_used,
                error,
            }) => Self::EvmInnerCall {
                call: call.clone(),
                depth: *depth,
                selector: selector_text(selector),
                gas_used: *gas_used,
                error: error.clone(),
            },
            NativeDetail::Tron(TronDetail::Transaction(tx)) => Self::TronTransaction {
                result: tx.result.clone(),
                revert_reason: tx.revert_reason.clone(),
                note: tx.note.as_ref().map(Into::into),
                fee: tx.fee,
                fee_limit: tx.fee_limit,
                energy_used: tx.energy_used,
                bandwidth_used: tx.bandwidth_used,
            },
            NativeDetail::Tron(TronDetail::Contract {
                contract,
                selector,
                resource,
                parameters,
            }) => Self::TronContract {
                contract: contract.clone(),
                selector: selector_text(selector),
                resource: resource.clone(),
                parameters: parameters.text.clone(),
                parameters_cut: parameters.cut,
            },
            NativeDetail::Tron(TronDetail::Log { topic }) => Self::TronLog {
                topic: topic.map(|topic| topic.to_string()),
            },
            NativeDetail::Tron(TronDetail::InnerCall {
                hash,
                note,
                rejected,
            }) => Self::TronInnerCall {
                hash: hash.clone(),
                note: note.as_ref().map(Into::into),
                rejected: *rejected,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use adapters::eth::native::{RawParts, tron};
    use domain::{
        chain::TRON_MAINNET,
        native::{NativeLimits, NativePlace},
    };
    use serde_json::{Value, json};

    use super::*;

    const OWNER: &str = "418f410a6999f56703f9299df5fbb7e43e07c1324e";

    fn vote() -> NativeTransaction {
        tron::read(&RawParts {
            chain: TRON_MAINNET,
            key: &"ab".repeat(32),
            place: NativePlace {
                block: 5,
                index: 2,
                timestamp: Some(9),
            },
            tx: &json!({
                "ret": [{ "contractRet": "SUCCESS" }],
                "raw_data": { "contract": [{
                    "type": "WithdrawBalanceContract",
                    "parameter": { "value": { "owner_address": OWNER } }
                }] }
            }),
            receipt: &json!({ "id": "x", "withdraw_amount": 12, "log": [{ "address": OWNER, "topics": [] }] }),
            trace: &Value::Null,
        })
    }

    #[test]
    fn a_system_operation_keeps_its_wire_shape() {
        let told = serde_json::to_value(NativeTransactionResponse::from(&vote())).unwrap();
        let owner = "0x8f410a6999f56703f9299df5fbb7e43e07c1324e";

        assert_eq!(told["operation"], "WithdrawBalanceContract");
        assert_eq!(told["outcome"], "applied");
        assert_eq!(told["inner_calls"], "no_code");
        assert_eq!(told["detail"]["kind"], "tron_transaction");
        assert_eq!(told["links"][0]["kind"], "operation");
        assert_eq!(told["links"][0]["from"], owner);
        assert_eq!(told["links"][0]["to"], Value::Null);
        assert_eq!(
            told["links"][0]["detail"]["contract"],
            "WithdrawBalanceContract"
        );
        assert_eq!(
            told["links"][1]["origin"],
            json!({ "part": "receipt", "index": null, "path": "receipt.withdraw_amount" })
        );
        assert_eq!(
            told["links"][1]["amount"],
            json!({ "asset": { "kind": "native", "id": null }, "item": null, "amount": "12", "exact": true })
        );
        assert_eq!(told["unrecognized"][0]["reason"], "unknown_event");
        assert_eq!(told["unrecognized"][0]["at"], owner);
        assert_eq!(told["unrecognized"][0]["order"], 2);
    }

    #[test]
    fn a_node_carries_labels_with_their_source() {
        let mut graph = NativeGraph::default();
        graph
            .admit(
                vote(),
                &NativeLimits {
                    max_transactions: 1,
                    max_nodes: 1,
                    max_entries: 9,
                },
            )
            .unwrap();
        let address = EthAddress::from_tron_hex(OWNER).unwrap();
        let own = OwnLabels::from([(
            address,
            vec![AddressLabel::new("Pool".to_owned(), "tronscan".to_owned())],
        )]);
        let node = NativeNodeResponse::new(&graph.nodes()[0], &own, &ExtraLabels::new());
        assert_eq!(
            serde_json::to_value(node).unwrap(),
            json!({
                "id": address.to_string(),
                "kind": "account",
                "transactions": 1,
                "labels": [{ "value": "Pool", "source": "tronscan", "warning": false }]
            })
        );
    }
}
