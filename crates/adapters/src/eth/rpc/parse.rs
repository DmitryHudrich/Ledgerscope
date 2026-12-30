use alloy::{
    consensus::Transaction,
    network::{
        AnyRpcBlock, AnyRpcTransaction, AnyTransactionReceipt, ReceiptResponse, TransactionResponse,
    },
    rpc::types::Log,
};
use alloy_primitives::TxHash;

use application::eth::ports::FoundLog;
use domain::eth::{EthAddress, EthLog, EthReceipt, EthTx};

pub fn block_txs(block: &AnyRpcBlock) -> Vec<EthTx> {
    block
        .transactions
        .txns()
        .map(|found| {
            tx(
                found,
                found.block_number.unwrap_or(block.header.number),
                block.header.timestamp,
            )
        })
        .collect()
}

pub fn tx(found: &AnyRpcTransaction, block: u64, time: u64) -> EthTx {
    EthTx::builder()
        .tx_hash(found.tx_hash())
        .block_number(block)
        .timestamp(time)
        .amount(found.value())
        .from(EthAddress::from(found.from()))
        .maybe_to(found.to().map(EthAddress::from))
        .data(found.input().clone())
        .build()
}

pub fn block_receipts(receipts: &[AnyTransactionReceipt]) -> Vec<(TxHash, EthReceipt)> {
    receipts
        .iter()
        .map(|found| (found.transaction_hash, receipt(found)))
        .collect()
}

pub fn receipt(receipt: &AnyTransactionReceipt) -> EthReceipt {
    EthReceipt::new(
        receipt.status(),
        receipt.contract_address().map(EthAddress::from),
        receipt.inner.inner.logs().iter().map(log).collect(),
    )
}

pub fn log(log: &Log) -> EthLog {
    EthLog::new(
        EthAddress::from(log.inner.address),
        log.inner.topics().to_vec(),
        log.inner.data.data.clone(),
    )
}

pub fn found_logs(found: &[Log]) -> Vec<FoundLog> {
    found
        .iter()
        .filter(|log| !log.removed)
        .filter_map(|found| {
            Some(FoundLog {
                log: log(found),
                block: found.block_number?,
                tx_hash: found.transaction_hash?,
            })
        })
        .collect()
}
