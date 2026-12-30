use std::{collections::HashMap, io, sync::Arc};

use crate::eth::{
    ClickhouseTxRepository,
    raw::{RawBlock, RawSource, RawTx, tx_key},
    rpc::{parse, pool::RpcPool},
};
use alloy::{
    eips::{BlockId, BlockNumberOrTag},
    network::{AnyNetwork, AnyRpcBlock, AnyTransactionReceipt, TransactionBuilder},
    providers::{Provider, RootProvider},
    rpc::{
        client::{BatchRequest, ClientBuilder},
        json_rpc::{RpcRecv, RpcSend},
        types::{Filter, TransactionInput, TransactionRequest},
    },
    serde::WithOtherFields,
    transports::TransportError,
};
use alloy_primitives::{Address, Bytes, TxHash, U256};
use application::{
    BoxStream,
    eth::ports::{EthRpcSource, EthTxSource, FoundLog, LogQuery, Reverted},
};
use domain::eth::{BlockRef, EthAddress, EthReceipt, MinedTx, NativeMove, SourceKind, TagSource};
use futures::{StreamExt, TryStreamExt};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub const DEFAULT_RATE_LIMIT_RPS: u32 = 15;

const TRACE_SOURCE: &str = "evm_node.debug_trace";
const REVERTED_CODE: i64 = 3;
const BALANCE_OF: [u8; 4] = [0x70, 0xa0, 0x82, 0x31];
pub const DEFAULT_BATCH_BLOCKS: usize = 10;
const CHUNKS_PER_NODE: usize = 2;
const MIN_CHUNKS_IN_FLIGHT: usize = 4;
const MAX_CHUNKS_IN_FLIGHT: usize = 32;

pub struct RpcTxSource {
    provider: RootProvider<AnyNetwork>,
    pool: Arc<RpcPool>,
    batch_blocks: usize,
    archive: Option<ClickhouseTxRepository>,
}

pub fn trace_source() -> TagSource {
    TagSource::new(SourceKind::Provider, TRACE_SOURCE, 1)
}

impl RpcTxSource {
    pub fn new(pool: Arc<RpcPool>) -> Self {
        let client = ClientBuilder::default().transport(pool.transport(), false);

        Self {
            provider: RootProvider::new(client),
            pool,
            batch_blocks: DEFAULT_BATCH_BLOCKS,
            archive: None,
        }
    }

    pub fn with_archive(self, archive: Option<ClickhouseTxRepository>) -> Self {
        Self { archive, ..self }
    }

    pub fn with_batch_blocks(self, batch_blocks: usize) -> Self {
        Self {
            batch_blocks: batch_blocks.max(1),
            ..self
        }
    }

    fn chunks_in_flight(&self) -> usize {
        (self.pool.len() * CHUNKS_PER_NODE).clamp(MIN_CHUNKS_IN_FLIGHT, MAX_CHUNKS_IN_FLIGHT)
    }

    async fn batch<Params, Resp>(
        &self,
        method: &'static str,
        from_block: u64,
        to_block: u64,
        params: impl Fn(u64) -> Params,
    ) -> Result<Vec<Resp>, io::Error>
    where
        Params: RpcSend,
        Resp: RpcRecv,
    {
        let blocks: Vec<u64> = (from_block..=to_block).collect();
        let mut chunks = Vec::new();
        for chunk in blocks.chunks(self.batch_blocks) {
            chunks.push(self.batch_chunk(method, chunk, &params));
        }

        let answers: Vec<Vec<Resp>> = futures::stream::iter(chunks)
            .buffered(self.chunks_in_flight())
            .try_collect()
            .await?;

        Ok(answers.into_iter().flatten().collect())
    }

    async fn batch_chunk<Params, Resp>(
        &self,
        method: &'static str,
        chunk: &[u64],
        params: &impl Fn(u64) -> Params,
    ) -> Result<Vec<Resp>, io::Error>
    where
        Params: RpcSend,
        Resp: RpcRecv,
    {
        let mut batch = BatchRequest::new(self.provider.client());
        let mut waiters = Vec::with_capacity(chunk.len());

        for &block in chunk {
            let waiter = batch
                .add_call::<Params, Option<Resp>>(method, &params(block))
                .map_err(|error| {
                    io::Error::other(format!("{method} for block {block}: {error}"))
                })?;

            waiters.push(waiter);
        }

        batch
            .send()
            .await
            .map_err(|error| io::Error::other(format!("{method} failed: {error}")))?;

        let mut answers = Vec::with_capacity(chunk.len());
        for (&block, waiter) in chunk.iter().zip(waiters) {
            match waiter.await {
                Ok(Some(answer)) => answers.push(answer),
                Ok(None) => {
                    return Err(io::Error::other(format!(
                        "{method} knows nothing about block {block}"
                    )));
                }
                Err(error) => {
                    return Err(io::Error::other(format!(
                        "{method} for block {block}: {error}"
                    )));
                }
            }
        }

        Ok(answers)
    }

    async fn raw_values(&self, from: u64, to: u64) -> io::Result<(Vec<Value>, Vec<Value>)> {
        let blocks = self.batch::<_, Value>("eth_getBlockByNumber", from, to, |block_number| {
            (BlockNumberOrTag::Number(block_number), true)
        });

        let receipts = self.batch::<_, Value>("eth_getBlockReceipts", from, to, |block_number| {
            (BlockNumberOrTag::Number(block_number),)
        });

        futures::future::try_join(blocks, receipts).await
    }

    async fn mined_txs(&self, from_block: u64, to_block: u64) -> Result<Vec<MinedTx>, io::Error> {
        let (blocks, receipts) = self.raw_values(from_block, to_block).await?;

        if let Some(archive) = &self.archive {
            let raw = raw_blocks_of(from_block, &blocks, &receipts);
            if let Err(error) = archive.save_raw(&raw).await {
                tracing::warn!("raw data of {from_block}..={to_block} was not stored: {error}");
            }
        }

        let blocks: Vec<AnyRpcBlock> = typed(blocks)?;
        let receipts: Vec<Vec<AnyTransactionReceipt>> = typed(receipts)?;

        let receipts: HashMap<TxHash, EthReceipt> = receipts
            .iter()
            .flat_map(|receipts| parse::block_receipts(receipts))
            .collect();

        let mut mined = Vec::new();
        for block in &blocks {
            for tx in parse::block_txs(block) {
                match receipts.get(tx.tx_hash()) {
                    Some(receipt) => mined.push(MinedTx::new(tx, receipt.clone())),
                    None => tracing::warn!("no receipt for {}, skipping it", tx.tx_hash()),
                }
            }
        }

        Ok(mined)
    }
}

fn typed<T: DeserializeOwned>(values: Vec<Value>) -> io::Result<Vec<T>> {
    values
        .into_iter()
        .map(|value| {
            serde_json::from_value(value)
                .map_err(|error| io::Error::other(format!("the node sent an odd answer: {error}")))
        })
        .collect()
}

fn raw_blocks_of(from: u64, blocks: &[Value], receipts: &[Value]) -> Vec<RawBlock> {
    blocks
        .iter()
        .zip(receipts)
        .zip(from..)
        .map(|((block, receipts), number)| {
            let by_hash: HashMap<String, &Value> = receipts
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|receipt| {
                    Some((tx_key(receipt.get("transactionHash")?.as_str()?), receipt))
                })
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
                    let tx_hash = tx_key(tx.get("hash")?.as_str()?);
                    let receipt = by_hash
                        .get(&tx_hash)
                        .map_or(Value::Null, |found| (*found).clone());
                    Some(RawTx {
                        tx_hash,
                        index,
                        tx: tx.clone(),
                        receipt,
                    })
                })
                .collect();
            RawBlock {
                number,
                header,
                txs,
            }
        })
        .collect()
}

#[async_trait::async_trait]
impl RawSource for RpcTxSource {
    async fn raw_blocks(&self, from: u64, to: u64) -> io::Result<Vec<RawBlock>> {
        let (blocks, receipts) = self.raw_values(from, to).await?;
        Ok(raw_blocks_of(from, &blocks, &receipts))
    }

    fn traces_apart(&self) -> bool {
        self.pool.debug_calls()
    }

    async fn traces(&self, from: u64, to: u64) -> io::Result<Vec<(u64, Value)>> {
        let traces = self
            .batch::<_, Value>("debug_traceBlockByNumber", from, to, |block_number| {
                (
                    BlockNumberOrTag::Number(block_number),
                    json!({ "tracer": "callTracer" }),
                )
            })
            .await?;
        Ok((from..).zip(traces).collect())
    }
}

fn native_moves(trace: &Value) -> io::Result<Option<Vec<NativeMove>>> {
    if !trace["from"].is_string() || !trace["type"].is_string() {
        return Ok(None);
    }
    let broken = |what: &str| io::Error::other(format!("a traced call has an unreadable {what}"));
    let address = |value: &Value, what: &str| {
        value
            .as_str()
            .and_then(|raw| raw.parse::<EthAddress>().ok())
            .ok_or_else(|| broken(what))
    };
    let mut moves = Vec::new();
    let mut waiting = vec![(trace, true)];
    while let Some((call, outermost)) = waiting.pop() {
        if call.get("error").is_some_and(|error| !error.is_null()) {
            continue;
        }
        let kind = call["type"].as_str().ok_or_else(|| broken("type"))?;
        if !outermost && matches!(kind, "CALL" | "CREATE" | "CREATE2" | "SELFDESTRUCT") {
            let amount = match &call["value"] {
                Value::Null => U256::ZERO,
                value => value
                    .as_str()
                    .and_then(|raw| raw.parse().ok())
                    .ok_or_else(|| broken("value"))?,
            };
            if !amount.is_zero() {
                moves.push(NativeMove {
                    from: address(&call["from"], "sender")?,
                    to: address(&call["to"], "recipient")?,
                    amount,
                });
            }
        }
        if let Some(inner) = call["calls"].as_array() {
            waiting.extend(inner.iter().rev().map(|call| (call, false)));
        }
    }
    Ok(Some(moves))
}

fn block_id(block: BlockRef) -> BlockId {
    match block {
        BlockRef::Latest => BlockId::latest(),
        BlockRef::Number(number) => BlockId::number(number),
    }
}

fn call_failure(error: TransportError) -> io::Error {
    let refused = error.as_error_resp().is_some_and(|answer| {
        answer.code == REVERTED_CODE || answer.message.contains("execution reverted")
    });
    if refused {
        io::Error::other(Reverted::new(format!("eth_call failed: {error}")))
    } else {
        io::Error::other(format!("eth_call failed: {error}"))
    }
}

#[async_trait::async_trait]
impl EthRpcSource for RpcTxSource {
    async fn head_block(&self) -> Result<u64, io::Error> {
        self.provider
            .get_block_number()
            .await
            .map_err(|error| io::Error::other(format!("eth_blockNumber failed: {error}")))
    }

    async fn call(
        &self,
        to: &EthAddress,
        data: &[u8],
        block: BlockRef,
    ) -> Result<Bytes, io::Error> {
        let request = TransactionRequest::default()
            .with_to(to.address())
            .input(TransactionInput::new(Bytes::copy_from_slice(data)));

        self.provider
            .call(WithOtherFields::new(request))
            .block(block_id(block))
            .await
            .map_err(call_failure)
    }

    async fn code(&self, address: &EthAddress, block: BlockRef) -> Result<Bytes, io::Error> {
        self.provider
            .get_code_at(address.address())
            .block_id(block_id(block))
            .await
            .map_err(|error| io::Error::other(format!("eth_getCode failed: {error}")))
    }

    async fn balance_at(
        &self,
        owner: &EthAddress,
        token: Option<&EthAddress>,
        block: u64,
    ) -> Result<Option<U256>, io::Error> {
        let Some(token) = token else {
            return self
                .provider
                .get_balance(owner.address())
                .number(block)
                .await
                .map(Some)
                .map_err(|error| io::Error::other(format!("eth_getBalance failed: {error}")));
        };
        let mut data = Vec::with_capacity(36);
        data.extend_from_slice(&BALANCE_OF);
        data.extend_from_slice(&[0; 12]);
        data.extend_from_slice(owner.address().as_slice());
        let answer = self.call(token, &data, BlockRef::Number(block)).await?;
        Ok((answer.len() == 32).then(|| U256::from_be_slice(&answer)))
    }

    async fn logs(&self, query: &LogQuery) -> Result<Option<Vec<FoundLog>>, io::Error> {
        let mut filter = Filter::new()
            .from_block(query.from_block)
            .to_block(query.to_block);
        if !query.addresses.is_empty() {
            filter = filter.address(
                query
                    .addresses
                    .iter()
                    .map(|address| Address::from(**address.address()))
                    .collect::<Vec<_>>(),
            );
        }
        if !query.events.is_empty() {
            filter = filter.event_signature(query.events.clone());
        }
        let [first, second, third] = query.topics;
        if let Some(topic) = first {
            filter = filter.topic1(topic);
        }
        if let Some(topic) = second {
            filter = filter.topic2(topic);
        }
        if let Some(topic) = third {
            filter = filter.topic3(topic);
        }
        let found = self
            .provider
            .get_logs(&filter)
            .await
            .map_err(|error| io::Error::other(format!("eth_getLogs failed: {error}")))?;
        Ok(Some(parse::found_logs(&found)))
    }

    async fn block_time(&self, block: u64) -> Result<Option<u64>, io::Error> {
        let found = self
            .provider
            .get_block_by_number(BlockNumberOrTag::Number(block))
            .await
            .map_err(|error| io::Error::other(format!("eth_getBlockByNumber failed: {error}")))?;
        Ok(found.map(|block| block.header.timestamp))
    }

    async fn receipt(&self, tx_hash: &TxHash) -> Result<Option<EthReceipt>, io::Error> {
        let found = self
            .provider
            .get_transaction_receipt(*tx_hash)
            .await
            .map_err(|error| {
                io::Error::other(format!("eth_getTransactionReceipt failed: {error}"))
            })?;

        Ok(found.as_ref().map(parse::receipt))
    }

    async fn mined(&self, hash: &TxHash) -> Result<Option<MinedTx>, io::Error> {
        let failed = |error: TransportError| {
            io::Error::other(format!("a transaction could not be read: {error}"))
        };
        let (tx, receipt) = futures::future::try_join(
            self.provider.get_transaction_by_hash(*hash).into_future(),
            self.provider.get_transaction_receipt(*hash).into_future(),
        )
        .await
        .map_err(failed)?;
        let (Some(tx), Some(receipt)) = (tx, receipt) else {
            return Ok(None);
        };
        let Some(block) = tx.block_number else {
            return Ok(None);
        };
        let Some(time) = self.block_time(block).await? else {
            return Ok(None);
        };
        Ok(Some(MinedTx::new(
            parse::tx(&tx, block, time),
            parse::receipt(&receipt),
        )))
    }

    async fn native_moves(&self, tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
        if !self.pool.debug_calls() {
            return Ok(None);
        }
        let trace: Value = self
            .provider
            .raw_request(
                "debug_traceTransaction".into(),
                (*tx, json!({ "tracer": "callTracer" })),
            )
            .await
            .map_err(|error| io::Error::other(format!("debug_traceTransaction failed: {error}")))?;
        native_moves(&trace)
    }
}

#[async_trait::async_trait]
impl EthTxSource for RpcTxSource {
    fn parallelism(&self) -> Option<usize> {
        Some(self.pool.len())
    }

    async fn txs(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> BoxStream<'_, Result<MinedTx, io::Error>> {
        let result = self.mined_txs(lower_block, highest_block).await;

        Box::pin(async_stream::stream! {
            match result {
                Ok(mined) => {
                    for tx in mined {
                        yield Ok(tx);
                    }
                }
                Err(e) => {
                    yield Err(e);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_moves_leave_out_reverted_and_borrowed_value() {
        let (a, b, c) = ("11".repeat(20), "22".repeat(20), "33".repeat(20));
        let (a, b, c) = (format!("0x{a}"), format!("0x{b}"), format!("0x{c}"));
        let trace = json!({ "type": "CALL", "from": a, "to": b, "value": "0x9", "calls": [
            { "type": "CALL", "from": b, "to": c, "value": "0x5" },
            { "type": "DELEGATECALL", "from": b, "to": c, "value": "0x9", "calls": [
                { "type": "CALL", "from": b, "to": a, "value": "0x3" }
            ] },
            { "type": "CALL", "from": b, "to": c, "value": "0x7", "error": "execution reverted",
              "calls": [{ "type": "CALL", "from": c, "to": a, "value": "0x7" }] },
            { "type": "STATICCALL", "from": b, "to": c }
        ] });
        let moves = native_moves(&trace).unwrap().unwrap();
        let amounts: Vec<U256> = moves.iter().map(|step| step.amount).collect();
        assert_eq!(amounts, vec![U256::from(5), U256::from(3)]);
        assert!(native_moves(&Value::Null).unwrap().is_none());
        let broken = json!({ "type": "CALL", "from": a, "to": b, "calls": [
            { "type": "CALL", "from": b, "to": c, "value": "what" }
        ] });
        assert!(native_moves(&broken).is_err());
    }

    #[test]
    fn a_block_is_split_into_its_header_and_transactions_with_receipts() {
        let blocks = [json!({
            "number": "0x5",
            "miner": "0xabc",
            "transactions": [{ "hash": "0xAA", "nonce": "0x1" }, { "hash": "0xbb" }]
        })];
        let receipts = [json!([{ "transactionHash": "0xaa", "gasUsed": "0x5208" }])];
        let split = raw_blocks_of(5, &blocks, &receipts);

        assert_eq!(
            split[0].header,
            json!({ "number": "0x5", "miner": "0xabc" })
        );
        assert_eq!(split[0].txs[0].tx["nonce"], "0x1");
        assert_eq!(split[0].txs[0].receipt["gasUsed"], "0x5208");
        assert_eq!(split[0].txs[1].receipt, Value::Null);
        assert_eq!(split[0].txs[1].index, 1);
    }
}
