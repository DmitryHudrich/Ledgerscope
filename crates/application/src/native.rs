use std::io;

use domain::{
    eth::{BlockRange, EthAddress},
    native::{NativeGraph, NativeLimits, NativeTransaction},
};

pub const PAGE: u32 = 200;

#[derive(Clone, Debug, Default)]
pub struct NativeQuery {
    pub span: Option<BlockRange>,
    pub address: Option<EthAddress>,
    pub hashes: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeStock {
    pub transactions: u64,
    pub blocks: u64,
}

#[async_trait::async_trait]
pub trait NativeTxSource: Send + Sync {
    async fn stock(&self, query: &NativeQuery) -> io::Result<NativeStock>;

    async fn transactions(
        &self,
        query: &NativeQuery,
        offset: u64,
        limit: u32,
    ) -> io::Result<Vec<NativeTransaction>>;
}

pub async fn native_graph(
    source: &dyn NativeTxSource,
    query: &NativeQuery,
    limits: &NativeLimits,
) -> io::Result<NativeGraph> {
    let mut graph = NativeGraph::default();
    let mut offset = 0;
    loop {
        let room = limits
            .max_transactions
            .saturating_sub(graph.transactions().len());
        let asked = u32::try_from(room.saturating_add(1)).map_or(PAGE, |room| room.min(PAGE));
        let page = source.transactions(query, offset, asked).await?;
        let told = page.len() as u64;
        for transaction in page {
            if graph.admit(transaction, limits).is_err() {
                return Ok(graph);
            }
        }
        if told < u64::from(asked) {
            return Ok(graph);
        }
        offset += told;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use domain::{
        chain::{Bucket, ChainAddress, ETHEREUM, TxRef},
        native::{
            EvmDetail, EvmTx, NativeDetail, NativeKind, NativeLimit, NativePlace, Origin, Outcome,
        },
    };

    use super::*;

    struct Fixed {
        total: u64,
        stall_at: Option<u64>,
        asked: AtomicUsize,
    }

    fn transaction(id: u64) -> NativeTransaction {
        let detail = NativeDetail::Evm(EvmDetail::Transaction(EvmTx::default()));
        let mut found = NativeTransaction::new(
            TxRef {
                chain: ETHEREUM,
                id: Box::new(id.to_be_bytes()),
            },
            NativePlace {
                block: id,
                index: 0,
                timestamp: None,
            },
            detail.clone(),
        );
        let party = ChainAddress::new(ETHEREUM, &[id as u8; 20]).map(Bucket::Account);
        found.link(
            Origin::transaction("tx.value"),
            NativeKind::Transfer,
            (party, None),
            None,
            Outcome::Applied,
            detail,
        );
        found
    }

    #[async_trait::async_trait]
    impl NativeTxSource for Fixed {
        async fn stock(&self, _query: &NativeQuery) -> io::Result<NativeStock> {
            Ok(NativeStock::default())
        }

        async fn transactions(
            &self,
            _query: &NativeQuery,
            offset: u64,
            limit: u32,
        ) -> io::Result<Vec<NativeTransaction>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if self.stall_at.is_some_and(|stall| offset >= stall) {
                std::future::pending::<()>().await;
            }
            let end = self.total.min(offset + u64::from(limit));
            Ok((offset..end).map(transaction).collect())
        }
    }

    fn source(total: u64, stall_at: Option<u64>) -> Fixed {
        Fixed {
            total,
            stall_at,
            asked: AtomicUsize::new(0),
        }
    }

    fn limits(max_transactions: usize, max_nodes: usize) -> NativeLimits {
        NativeLimits {
            max_transactions,
            max_nodes,
            max_entries: 10_000,
        }
    }

    #[tokio::test]
    async fn every_page_is_read_until_the_span_ends() {
        let source = source(450, None);
        let graph = native_graph(&source, &NativeQuery::default(), &limits(1_000, 1_000))
            .await
            .unwrap();
        assert_eq!(graph.transactions().len(), 450);
        assert_eq!(graph.truncated(), None);
        assert_eq!(source.asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_span_that_fits_exactly_is_not_called_truncated() {
        for (total, truncated) in [(200, None), (201, Some(NativeLimit::Transactions))] {
            let source = source(total, None);
            let graph = native_graph(&source, &NativeQuery::default(), &limits(200, 1_000))
                .await
                .unwrap();
            assert_eq!(graph.transactions().len(), 200);
            assert_eq!(graph.truncated(), truncated);
        }
    }

    #[tokio::test]
    async fn the_node_limit_stops_the_reading() {
        let source = source(1_000, None);
        let graph = native_graph(&source, &NativeQuery::default(), &limits(1_000, 5))
            .await
            .unwrap();
        assert_eq!(graph.nodes().len(), 5);
        assert_eq!(graph.truncated(), Some(NativeLimit::Nodes));
        assert_eq!(source.asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_dropped_request_asks_for_no_more_pages() {
        let source = source(1_000, Some(200));
        let query = NativeQuery::default();
        let limits = limits(1_000, 1_000);
        let cut = tokio::time::timeout(
            std::time::Duration::from_millis(20),
            native_graph(&source, &query, &limits),
        )
        .await;
        assert!(cut.is_err());
        assert_eq!(source.asked.load(Ordering::SeqCst), 2);
    }
}
