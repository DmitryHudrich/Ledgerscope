use std::{
    collections::HashMap,
    io,
    str::FromStr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use alloy_primitives::{B256, Bytes, TxHash, U256};
use application::{
    BoxStream,
    eth::{
        methods::{is_token_method, selector_of},
        ports::{EthRpcSource, EthTxSource, FoundLog, LogQuery, NativeMoveRepository, Reverted},
    },
};
use domain::{
    eth::{
        BlockRef, EthAddress, EthLog, EthReceipt, EthTx, IssuedAsset, MinedTx, NativeMove,
        SourceKind, TagSource,
    },
    native::NativeTransaction,
};
use futures::{StreamExt, TryStreamExt};
use reqwest::Url;
use serde_json::{Value, json};

use crate::eth::{
    ClickhouseTxRepository,
    native::{self, RawParts},
    raw::{RawBlock, RawSource, RawTx, tx_key},
    rpc::RpcPool,
};

pub use domain::chain::{TRON_MAINNET, TRON_NILE, TRON_SHASTA};

pub const TRON_TESTNETS: [u64; 2] = [TRON_NILE, TRON_SHASTA];

const BLOCKS_IN_FLIGHT: usize = 4;
const BLOCK_WITH_INNER_CALLS: u64 = 87_792_269;
const INNER_SOURCE: &str = "tron_node.internal_transactions";
const PROVEN_QUEUE: Duration = Duration::from_secs(2);
const INNER_QUEUE: Duration = Duration::from_secs(5);
const PROVEN_WAIT: Duration = Duration::from_secs(8);
const MOST_TOLD: usize = 20_000;
const INNER_CALLS: &str = "internal_transactions";
const SUCCESS: &str = "SUCCESS";
const REVERT_PREFIX: &str = "REVERT";
const REFUSED_CALLS: [&str; 3] = [
    REVERT_PREFIX,
    "CONTRACT_VALIDATE_ERROR",
    "CONTRACT_EXE_ERROR",
];
const ZERO_OWNER: &str = "410000000000000000000000000000000000000000";

const MAINNET_NODES: &[&str] = &[
    "https://api.trongrid.io",
    "https://tron-rpc.publicnode.com",
    "https://tron.publicnode.com",
    "https://tron.api.pocket.network",
    "https://api.tronstack.io",
];
const NILE_NODES: &[&str] = &["https://nile.trongrid.io"];
const SHASTA_NODES: &[&str] = &["https://api.shasta.trongrid.io"];

fn action_of(kind: &str, value: &Value) -> String {
    let name = kind.trim_end_matches("Contract");
    if !matches!(name, "DelegateResource" | "UnDelegateResource") {
        return name.to_owned();
    }
    let energy = match &value["resource"] {
        Value::String(resource) => resource == "ENERGY",
        Value::Number(code) => code.as_u64() == Some(1),
        _ => false,
    };
    format!("{name}/{}", if energy { "ENERGY" } else { "BANDWIDTH" })
}

const KNOWN_INNER_CALLS: &str = "1807303c5677260e61c8447a713ca1bd946348fe538d3229d2aa422f318628ba";

pub(crate) const COUNTERPARTY_FIELDS: [&str; 5] = [
    "to_address",
    "receiver_address",
    "account_address",
    "contract_address",
    "exchange_id",
];
pub(crate) const AMOUNT_FIELDS: [&str; 5] = [
    "amount",
    "balance",
    "frozen_balance",
    "unfreeze_balance",
    "quant",
];

pub fn chain_id_of_genesis(block_id: &str) -> Option<u64> {
    let hex = block_id.trim().trim_start_matches("0x");
    if hex.len() != 64 {
        return None;
    }
    u64::from_str_radix(hex.get(56..)?, 16).ok()
}

pub fn public_nodes(chain_id: u64) -> Vec<Url> {
    let nodes = match chain_id {
        TRON_MAINNET => MAINNET_NODES,
        TRON_NILE => NILE_NODES,
        TRON_SHASTA => SHASTA_NODES,
        _ => &[],
    };

    nodes
        .iter()
        .filter_map(|url| Url::parse(url).ok())
        .collect()
}

pub struct TronTxSource {
    pool: Arc<RpcPool>,
    assets: Mutex<HashMap<String, IssuedAsset>>,
    archive: Option<ClickhouseTxRepository>,
    told: Mutex<HashMap<TxHash, Vec<NativeMove>>>,
}

impl TronTxSource {
    pub fn new(pool: Arc<RpcPool>) -> Self {
        Self {
            pool,
            assets: Mutex::new(HashMap::new()),
            archive: None,
            told: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_archive(self, archive: Option<ClickhouseTxRepository>) -> Self {
        Self { archive, ..self }
    }

    async fn learn_inner_calls(&self) {
        self.pool
            .learn_who_serves(
                INNER_CALLS,
                "wallet/gettransactioninfobyid",
                &json!({ "value": KNOWN_INNER_CALLS }),
                |answer| answer.get("id").is_some(),
                |answer| answer[INNER_CALLS].is_array(),
            )
            .await;
    }

    async fn infos(&self, body: &Value, useful: impl Fn(&Value) -> bool) -> io::Result<Value> {
        let path = "wallet/gettransactioninfobyblocknum";
        if self.archive.is_none() {
            return self.pool.post_json(path, body, useful).await;
        }
        self.learn_inner_calls().await;
        self.pool
            .post_json_preferring(INNER_CALLS, path, body, useful, shows_inner_calls)
            .await
    }

    async fn fetched(&self, number: u64) -> io::Result<(Value, Value)> {
        let body = json!({ "num": number, "visible": false });
        let (block, infos) = futures::future::try_join(
            self.pool
                .post_json("wallet/getblockbynum", &body, |answer| {
                    answer.get("blockID").is_some()
                }),
            self.infos(&body, |answer| {
                answer.is_array() || answer.as_object().is_some_and(|map| map.is_empty())
            }),
        )
        .await?;

        let expected = block["transactions"].as_array().map_or(0, Vec::len);
        let infos = if infos.as_array().map_or(0, Vec::len) < expected {
            self.infos(&body, |answer| {
                answer.as_array().is_some_and(|list| list.len() >= expected)
            })
            .await?
        } else {
            infos
        };

        Ok((block, infos))
    }

    async fn block(&self, number: u64) -> io::Result<(Vec<MinedTx>, Vec<InnerMoves>)> {
        let (block, infos) = self.fetched(number).await?;

        if let Some(archive) = &self.archive {
            let raw = raw_block(number, &block, &infos);
            if let Err(error) = archive.save_raw(&[raw]).await {
                tracing::warn!("raw data of block {number} was not stored: {error}");
            }
        }

        let shows_inner = self.archive.is_some() && shows_inner_calls(&infos);
        let infos: HashMap<&str, &Value> = infos
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|info| Some((info.get("id")?.as_str()?, info)))
            .collect();

        let header = &block["block_header"]["raw_data"];
        let timestamp = header["timestamp"].as_u64().unwrap_or_default() / 1000;

        let mut mined = Vec::new();
        let mut inner = Vec::new();
        for tx in block["transactions"].as_array().into_iter().flatten() {
            let id = tx["txID"].as_str().unwrap_or_default();
            match self
                .read_tx(tx, infos.get(id).copied(), number, timestamp)
                .await
            {
                Ok(found) => {
                    if shows_inner && let Some(info) = infos.get(id) {
                        inner.extend(inner_moves_of(&found, info));
                    }
                    mined.push(found);
                }
                Err(error) => {
                    tracing::warn!("tron tx {id} in block {number} is unreadable: {error}")
                }
            }
        }

        Ok((mined, inner))
    }

    async fn inner_calls_soon(&self) -> io::Result<()> {
        self.learn_inner_calls().await;
        if self.pool.any_proven(INNER_CALLS)
            && !self.pool.proven_within(INNER_CALLS, INNER_QUEUE).await
        {
            return Err(io::Error::other(
                "the tron nodes that tell inner calls rest after too many requests",
            ));
        }
        Ok(())
    }

    async fn proven_info(&self, body: &Value) -> Option<Value> {
        let probe = json!({ "value": KNOWN_INNER_CALLS });
        let asked = self.pool.post_json_proven(
            INNER_CALLS,
            "wallet/gettransactioninfobyid",
            body,
            &probe,
            |answer| answer.get("id").is_some(),
            |answer| answer[INNER_CALLS].is_array(),
        );
        match tokio::time::timeout(PROVEN_WAIT, asked).await {
            Ok(Ok(info)) => Some(info),
            Ok(Err(error)) => {
                tracing::debug!("no node told a transaction with its inner calls: {error}");
                None
            }
            Err(_) => None,
        }
    }

    async fn info_of(&self, hash: &TxHash, body: &Value) -> io::Result<Value> {
        self.learn_inner_calls().await;
        let told = if self.pool.proven_within(INNER_CALLS, PROVEN_QUEUE).await {
            self.proven_info(body).await
        } else {
            None
        };
        let Some(info) = told else {
            return self
                .pool
                .post_json("wallet/gettransactioninfobyid", body, Value::is_object)
                .await;
        };
        if info["result"] != "FAILED"
            && let Ok(moves) = native_moves(&info)
        {
            let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
            if told.len() >= MOST_TOLD {
                told.clear();
            }
            told.insert(*hash, moves);
        }
        Ok(info)
    }

    async fn json_rpc(&self, method: &str, params: Value) -> io::Result<Value> {
        let mut answer = self
            .pool
            .post_json_preferring(
                method,
                "jsonrpc",
                &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
                |answer| answer.get("result").is_some(),
                |answer| answer["result"].is_array(),
            )
            .await?;
        Ok(answer["result"].take())
    }

    async fn read_tx(
        &self,
        tx: &Value,
        info: Option<&Value>,
        block_number: u64,
        timestamp: u64,
    ) -> io::Result<MinedTx> {
        let contract = &tx["raw_data"]["contract"][0];
        let kind = contract["type"].as_str().unwrap_or_default();
        let value = &contract["parameter"]["value"];

        let builder = EthTx::builder()
            .tx_hash(hash(tx["txID"].as_str().unwrap_or_default())?)
            .block_number(block_number)
            .timestamp(timestamp)
            .from(address(&value["owner_address"])?);

        let tx_built = match kind {
            "TransferContract" => builder
                .to(address(&value["to_address"])?)
                .amount(number(&value["amount"]))
                .data(Bytes::new())
                .build(),
            "TransferAssetContract" => builder
                .to(address(&value["to_address"])?)
                .amount(number(&value["amount"]))
                .data(Bytes::new())
                .asset(self.asset(&asset_id(&value["asset_name"])).await)
                .build(),
            "TriggerSmartContract" => builder
                .to(address(&value["contract_address"])?)
                .amount(number(&value["call_value"]))
                .data(bytes(&value["data"])?)
                .build(),
            "CreateSmartContract" => builder.amount(U256::ZERO).data(Bytes::new()).build(),
            other => builder
                .maybe_to(
                    COUNTERPARTY_FIELDS
                        .iter()
                        .find_map(|field| address(&value[*field]).ok()),
                )
                .amount(
                    AMOUNT_FIELDS
                        .iter()
                        .map(|field| number(&value[*field]))
                        .find(|amount| !amount.is_zero())
                        .unwrap_or_default(),
                )
                .data(Bytes::new())
                .action(action_of(other, value))
                .build(),
        };

        let succeeded = tx["ret"][0]["contractRet"]
            .as_str()
            .or_else(|| info.and_then(|info| info["receipt"]["result"].as_str()))
            .is_none_or(|result| result == SUCCESS);

        let deployed = kind == "CreateSmartContract";
        Ok(MinedTx::new(tx_built, receipt(info, succeeded, deployed)?))
    }

    async fn asset(&self, id: &str) -> IssuedAsset {
        if let Some(known) = self
            .assets
            .lock()
            .expect("the lock is never poisoned")
            .get(id)
        {
            return known.clone();
        }

        let found = self
            .pool
            .post_json(
                "wallet/getassetissuebyid",
                &json!({ "value": id }),
                Value::is_object,
            )
            .await;

        let asset = match found {
            Ok(issue) => IssuedAsset::new(
                id.to_owned(),
                text(&issue["abbr"])
                    .or_else(|| text(&issue["name"]))
                    .unwrap_or_else(|| id.to_owned()),
                issue["precision"]
                    .as_u64()
                    .and_then(|precision| u8::try_from(precision).ok())
                    .unwrap_or_default(),
            ),
            Err(error) => {
                tracing::warn!("trc-10 {id} keeps its id for a name: {error}");
                return IssuedAsset::new(id.to_owned(), id.to_owned(), 0);
            }
        };

        self.assets
            .lock()
            .expect("the lock is never poisoned")
            .insert(id.to_owned(), asset.clone());
        asset
    }
}

fn raw_block(number: u64, block: &Value, infos: &Value) -> RawBlock {
    let by_id: HashMap<&str, &Value> = infos
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|info| Some((info.get("id")?.as_str()?, info)))
        .collect();
    let mut header = block.clone();
    let txs = header
        .as_object_mut()
        .and_then(|fields| fields.remove("transactions"));
    let txs = txs
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .zip(0..)
        .filter_map(|(tx, index)| {
            let id = tx.get("txID")?.as_str()?;
            Some(RawTx {
                tx_hash: tx_key(id),
                index,
                tx: tx.clone(),
                receipt: by_id.get(id).map_or(Value::Null, |info| (*info).clone()),
            })
        })
        .collect();
    RawBlock {
        number,
        header,
        txs,
    }
}

#[async_trait::async_trait]
impl RawSource for TronTxSource {
    async fn raw_blocks(&self, from: u64, to: u64) -> io::Result<Vec<RawBlock>> {
        futures::stream::iter(from..=to)
            .map(|number| async move {
                let (block, infos) = self.fetched(number).await?;
                Ok::<_, io::Error>(raw_block(number, &block, &infos))
            })
            .buffered(BLOCKS_IN_FLIGHT)
            .try_collect()
            .await
    }

    fn spelled(&self, address: &EthAddress) -> String {
        address.tron_hex()
    }

    fn native(&self, parts: &RawParts<'_>) -> NativeTransaction {
        native::tron::read(parts)
    }
}

fn receipt(info: Option<&Value>, succeeded: bool, deployed: bool) -> io::Result<EthReceipt> {
    let Some(info) = info else {
        return Ok(EthReceipt::new(succeeded, None, Vec::new()));
    };

    let logs = info["log"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|log| {
            Ok(EthLog::new(
                address(&log["address"])?,
                log["topics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(word)
                    .collect::<io::Result<_>>()?,
                bytes(&log["data"])?,
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;

    Ok(EthReceipt::new(
        succeeded,
        deployed
            .then(|| address(&info["contract_address"]).ok())
            .flatten(),
        logs,
    ))
}

pub fn inner_source() -> TagSource {
    TagSource::new(SourceKind::Provider, INNER_SOURCE, 1)
}

type InnerMoves = (TxHash, Vec<NativeMove>);

fn moves_of_block(infos: &Value) -> Vec<InnerMoves> {
    infos
        .as_array()
        .into_iter()
        .flatten()
        .filter(|info| info.get("contract_address").is_some() && info["result"] != "FAILED")
        .filter_map(|info| Some((hash(info["id"].as_str()?).ok()?, native_moves(info).ok()?)))
        .collect()
}

fn shows_inner_calls(infos: &Value) -> bool {
    infos.as_array().into_iter().flatten().any(|info| {
        info[INNER_CALLS]
            .as_array()
            .is_some_and(|calls| !calls.is_empty())
    })
}

fn inner_moves_of(mined: &MinedTx, info: &Value) -> Option<InnerMoves> {
    let tx = mined.tx();
    if !mined.receipt().succeeded() || tx.action().is_some() || tx.data().is_empty() {
        return None;
    }
    let moves = native_moves(info).ok()?;
    if moves.is_empty() && selector_of(tx.data()).is_some_and(|method| is_token_method(&method)) {
        return None;
    }
    Some((*tx.tx_hash(), moves))
}

fn native_moves(info: &Value) -> io::Result<Vec<NativeMove>> {
    let mut moves = Vec::new();
    for call in info["internal_transactions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if call["rejected"].as_bool() == Some(true) {
            continue;
        }
        for value in call["callValueInfo"].as_array().into_iter().flatten() {
            if value.get("callValue").is_none() || value.get("tokenId").is_some() {
                continue;
            }
            let amount = value["callValue"]
                .as_u64()
                .ok_or_else(|| io::Error::other("an inner call moves an unreadable amount"))?;
            if amount > 0 {
                moves.push(NativeMove {
                    from: address(&call["caller_address"])?,
                    to: address(&call["transferTo_address"])?,
                    amount: U256::from(amount),
                });
            }
        }
    }
    Ok(moves)
}

fn address(value: &Value) -> io::Result<EthAddress> {
    let raw = value
        .as_str()
        .ok_or_else(|| io::Error::other("no address"))?;
    EthAddress::from_tron_hex(raw).map_err(io::Error::other)
}

fn hash(raw: &str) -> io::Result<TxHash> {
    TxHash::from_str(raw).map_err(|error| io::Error::other(format!("tx id {raw}: {error}")))
}

fn word(value: &Value) -> io::Result<B256> {
    let raw = value.as_str().unwrap_or_default();
    B256::from_str(raw).map_err(|error| io::Error::other(format!("topic {raw}: {error}")))
}

fn bytes(value: &Value) -> io::Result<Bytes> {
    match value.as_str() {
        None | Some("") => Ok(Bytes::new()),
        Some(raw) => {
            Bytes::from_str(raw).map_err(|error| io::Error::other(format!("hex {raw}: {error}")))
        }
    }
}

pub(crate) fn number(value: &Value) -> U256 {
    value
        .as_u64()
        .map(U256::from)
        .or_else(|| value.as_str().and_then(|raw| U256::from_str(raw).ok()))
        .unwrap_or_default()
}

pub(crate) fn text(value: &Value) -> Option<String> {
    let raw = value.as_str()?;
    let decoded = hex::decode(raw).ok()?;
    String::from_utf8(decoded)
        .ok()
        .filter(|text| !text.trim().is_empty())
}

fn asset_id(value: &Value) -> String {
    text(value).unwrap_or_else(|| value.as_str().unwrap_or_default().to_owned())
}

fn head(answer: &Value) -> io::Result<u64> {
    answer["block_header"]["raw_data"]["number"]
        .as_u64()
        .ok_or_else(|| io::Error::other("getblock named no block"))
}

#[async_trait::async_trait]
impl EthRpcSource for TronTxSource {
    async fn head_block(&self) -> Result<u64, io::Error> {
        let answer = self
            .pool
            .post_json("wallet/getblock", &json!({ "detail": false }), |answer| {
                answer.get("block_header").is_some()
            })
            .await?;

        head(&answer)
    }

    async fn call(
        &self,
        to: &EthAddress,
        data: &[u8],
        _block: BlockRef,
    ) -> Result<Bytes, io::Error> {
        let answer = self
            .pool
            .post_json(
                "wallet/triggerconstantcontract",
                &json!({
                    "owner_address": ZERO_OWNER,
                    "contract_address": to.tron_hex(),
                    "data": hex::encode(data),
                    "visible": false,
                }),
                |answer| answer.get("result").is_some(),
            )
            .await?;

        let result = &answer["result"];
        let message = text(&result["message"]).unwrap_or_default();
        if result["result"].as_bool() != Some(true) || message.starts_with(REVERT_PREFIX) {
            let code = result["code"].as_str().unwrap_or(REVERT_PREFIX);
            let detail = format!("triggerconstantcontract failed ({code}: {message})");
            let refused = message.starts_with(REVERT_PREFIX) || REFUSED_CALLS.contains(&code);
            return Err(if refused {
                io::Error::other(Reverted::new(detail))
            } else {
                io::Error::other(detail)
            });
        }

        bytes(&answer["constant_result"][0])
    }

    async fn code(&self, address: &EthAddress, _block: BlockRef) -> Result<Bytes, io::Error> {
        let answer = self
            .pool
            .post_json(
                "wallet/getcontract",
                &json!({ "value": address.tron_hex(), "visible": false }),
                Value::is_object,
            )
            .await?;

        if answer.get("contract_address").is_none() {
            return Ok(Bytes::new());
        }

        let code = bytes(&answer["bytecode"])?;
        Ok(if code.is_empty() {
            Bytes::from_static(&[0])
        } else {
            code
        })
    }

    async fn receipt(&self, tx_hash: &TxHash) -> Result<Option<EthReceipt>, io::Error> {
        let answer = self
            .pool
            .post_json(
                "wallet/gettransactioninfobyid",
                &json!({ "value": hex::encode(tx_hash) }),
                Value::is_object,
            )
            .await?;

        if answer.get("id").is_none() {
            return Ok(None);
        }

        let succeeded = answer["receipt"]["result"]
            .as_str()
            .is_none_or(|result| result == SUCCESS);
        receipt(Some(&answer), succeeded, false).map(Some)
    }

    async fn mined(&self, hash: &TxHash) -> Result<Option<MinedTx>, io::Error> {
        let body = json!({ "value": hex::encode(hash) });
        let (tx, info) = futures::future::try_join(
            self.pool
                .post_json("wallet/gettransactionbyid", &body, Value::is_object),
            self.info_of(hash, &body),
        )
        .await?;
        let (Some(_), Some(block)) = (tx.get("txID"), info["blockNumber"].as_u64()) else {
            return Ok(None);
        };
        let time = info["blockTimeStamp"].as_u64().unwrap_or_default() / 1_000;
        self.read_tx(&tx, Some(&info), block, time).await.map(Some)
    }

    async fn logs(&self, query: &LogQuery) -> Result<Option<Vec<FoundLog>>, io::Error> {
        let mut topics = vec![json!(query.events)];
        topics.extend(query.topics.iter().map(|topic| json!(topic)));
        while topics.last().is_some_and(Value::is_null) {
            topics.pop();
        }
        let addresses: Vec<String> = query
            .addresses
            .iter()
            .map(|address| format!("0x{}", hex::encode(address.address())))
            .collect();
        let found = self
            .json_rpc(
                "eth_getLogs",
                json!([{
                    "fromBlock": format!("{:#x}", query.from_block),
                    "toBlock": format!("{:#x}", query.to_block),
                    "address": addresses,
                    "topics": topics,
                }]),
            )
            .await?;
        let found: Vec<alloy::rpc::types::Log> = serde_json::from_value(found)
            .map_err(|error| io::Error::other(format!("odd logs from a tron node: {error}")))?;
        Ok(Some(crate::eth::rpc::found_logs(&found)))
    }

    async fn block_time(&self, block: u64) -> Result<Option<u64>, io::Error> {
        let answer = self
            .pool
            .post_json(
                "wallet/getblock",
                &json!({ "id_or_num": block.to_string(), "detail": false }),
                |answer| answer.get("block_header").is_some(),
            )
            .await?;
        Ok(answer["block_header"]["raw_data"]["timestamp"]
            .as_u64()
            .map(|time| time / 1_000))
    }

    fn told_moves(&self, tx: &TxHash) -> Option<Vec<NativeMove>> {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(tx)
            .cloned()
    }

    fn tells_moves_by_block(&self) -> bool {
        true
    }

    async fn native_moves_of_block(
        &self,
        block: u64,
    ) -> Result<Option<Vec<InnerMoves>>, io::Error> {
        self.inner_calls_soon().await?;
        let infos = self
            .pool
            .post_json_proven(
                INNER_CALLS,
                "wallet/gettransactioninfobyblocknum",
                &json!({ "num": block }),
                &json!({ "num": BLOCK_WITH_INNER_CALLS }),
                |answer| answer.as_array().is_some_and(|list| !list.is_empty()),
                shows_inner_calls,
            )
            .await?;
        Ok(Some(moves_of_block(&infos)))
    }

    async fn native_moves(&self, tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
        self.inner_calls_soon().await?;
        let answer = self
            .pool
            .post_json_proven(
                INNER_CALLS,
                "wallet/gettransactioninfobyid",
                &json!({ "value": hex::encode(tx) }),
                &json!({ "value": KNOWN_INNER_CALLS }),
                |answer| answer.get("id").is_some(),
                |answer| answer["internal_transactions"].is_array(),
            )
            .await?;
        native_moves(&answer).map(Some)
    }
}

#[async_trait::async_trait]
impl EthTxSource for TronTxSource {
    async fn txs(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> BoxStream<'_, Result<MinedTx, io::Error>> {
        let blocks: Result<Vec<(Vec<MinedTx>, Vec<InnerMoves>)>, io::Error> =
            futures::stream::iter(lower_block..=highest_block)
                .map(|number| self.block(number))
                .buffered(BLOCKS_IN_FLIGHT)
                .try_collect()
                .await;

        Box::pin(async_stream::stream! {
            match blocks {
                Ok(blocks) => {
                    let (mined, inner): (Vec<_>, Vec<_>) = blocks.into_iter().unzip();
                    if let Some(repository) = &self.archive {
                        let inner: Vec<InnerMoves> = inner.into_iter().flatten().collect();
                        if let Err(error) = repository.remember_native_moves(&inner, &inner_source()).await {
                            tracing::warn!("inner transfers of blocks {lower_block}..{highest_block} were not stored: {error}");
                        }
                    }
                    for tx in mined.into_iter().flatten() {
                        yield Ok(tx);
                    }
                }
                Err(error) => yield Err(error),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_moves_keep_only_trx_that_really_moved() {
        let router = "41a31d689a84244bc01be56e07aeafb7686f56bb89";
        let payer = "41aed84878a803c2e68017a12fc9a48532773ce3cd";
        let info = json!({ "internal_transactions": [
            { "caller_address": router, "transferTo_address": payer, "callValueInfo": [{}] },
            { "caller_address": router, "transferTo_address": payer,
              "callValueInfo": [{ "callValue": 458228835 }] },
            { "caller_address": router, "transferTo_address": payer, "rejected": true,
              "callValueInfo": [{ "callValue": 7 }] },
            { "caller_address": router, "transferTo_address": payer,
              "callValueInfo": [{ "callValue": 9, "tokenId": "1002000" }] }
        ] });
        let moves = native_moves(&info).unwrap();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].amount, U256::from(458_228_835u64));
        assert_eq!(moves[0].to, address(&json!(payer)).unwrap());
        assert!(native_moves(&json!({ "id": "aa" })).unwrap().is_empty());
    }

    #[test]
    fn trc10_names_come_out_of_hex() {
        assert_eq!(asset_id(&json!("31303035313933")), "1005193");
        assert_eq!(text(&json!("6761732e6269")).as_deref(), Some("gas.bi"));
    }

    #[test]
    fn a_tron_log_reads_like_an_evm_log() {
        let info = json!({
            "id": "9f448fef95d362d2b0e8c4d79b1b51a59bda01c70d478a3d1e1cf8b1f5251244",
            "contract_address": "41a614f803b6fd780986a42c78ec9c7f77e6ded13c",
            "log": [{
                "address": "a614f803b6fd780986a42c78ec9c7f77e6ded13c",
                "topics": [
                    "ddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef",
                    "000000000000000000000000c686c48436aec3a1dfce4ac5a4526c39366985ba",
                    "0000000000000000000000006853b7e828125061940940680b41e16a401f02b4"
                ],
                "data": "0000000000000000000000000000000000000000000000000000000008f0d180"
            }]
        });

        let receipt = receipt(Some(&info), true, false).unwrap();

        assert_eq!(receipt.logs().len(), 1);
        assert_eq!(
            receipt.logs()[0].address().tron_base58(),
            "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t"
        );
        assert_eq!(receipt.logs()[0].topics().len(), 3);
    }

    #[test]
    fn only_tron_chains_are_tron() {
        assert_eq!(
            chain_id_of_genesis("00000000000000001ebf88508a03865c71d452e25f4d51194196a1d22b6653dc"),
            Some(TRON_MAINNET)
        );
        assert_eq!(chain_id_of_genesis("2b6653dc"), None);
        assert_eq!(public_nodes(TRON_MAINNET).len(), MAINNET_NODES.len());
    }

    #[test]
    fn a_delegation_names_the_resource_it_lends() {
        let energy = json!({"resource": "ENERGY"});
        assert_eq!(
            action_of("DelegateResourceContract", &energy),
            "DelegateResource/ENERGY"
        );
        assert_eq!(
            action_of("UnDelegateResourceContract", &json!({})),
            "UnDelegateResource/BANDWIDTH"
        );
        assert_eq!(action_of("VoteWitnessContract", &energy), "VoteWitness");
    }

    #[test]
    fn a_block_tells_inner_moves_only_when_its_node_gives_them() {
        assert!(!shows_inner_calls(
            &json!([{ "id": "aa" }, { "id": "bb", "internal_transactions": [] }])
        ));
        assert!(shows_inner_calls(
            &json!([{ "id": "aa" }, { "id": "bb", "internal_transactions": [{}] }])
        ));
        assert!(!shows_inner_calls(&json!({})));
    }

    #[test]
    fn a_silent_call_is_known_to_move_nothing_but_a_token_transfer_is_left_out() {
        let owner = "41aed84878a803c2e68017a12fc9a48532773ce3cd";
        let call = |data: Vec<u8>, ok: bool| {
            MinedTx::new(
                EthTx::builder()
                    .tx_hash(TxHash::repeat_byte(1))
                    .block_number(1)
                    .timestamp(1)
                    .from(address(&json!(owner)).unwrap())
                    .to(address(&json!(owner)).unwrap())
                    .amount(U256::ZERO)
                    .data(Bytes::from(data))
                    .build(),
                EthReceipt::new(ok, None, Vec::new()),
            )
        };
        let silent = json!({ "id": "aa" });
        let (_, moves) = inner_moves_of(&call(vec![1, 2, 3, 4], true), &silent).unwrap();
        assert!(moves.is_empty());
        assert!(inner_moves_of(&call(vec![0xa9, 0x05, 0x9c, 0xbb], true), &silent).is_none());
        assert!(inner_moves_of(&call(vec![1, 2, 3, 4], false), &silent).is_none());
    }

    #[test]
    fn a_block_answer_covers_every_call_that_went_through() {
        let id = |byte: &str| byte.repeat(32);
        let infos = json!([
            { "id": id("aa"), "contract_address": "41" },
            { "id": id("bb"), "contract_address": "41", "result": "FAILED" },
            { "id": id("cc") }
        ]);
        let found = moves_of_block(&infos);
        assert_eq!(found.len(), 1);
        assert!(found[0].1.is_empty());
    }
}
