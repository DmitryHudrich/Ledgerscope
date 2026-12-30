use alloy_primitives::{B256, U256, address, b256};

use domain::eth::{EthAddress, EthLog, EthReceipt, EthTx, NativeMove, SourceKind, TagSource};

use crate::eth::ports::SourcedMoves;

pub const TRANSFER_TOPIC: B256 =
    b256!("0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef");
pub const APPROVAL_TOPIC: B256 =
    b256!("0x8c5be1e5ebec7d5bd14f71427d1e84f3dd0314c0f7b2291e5b200ac8c7c3b925");
pub const DEPOSIT_TOPIC: B256 =
    b256!("0xe1fffcc4923d04b559f4d29a8bfc6cda04eb5b0d3c460751c2402c5c5cc9109c");
pub const WITHDRAWAL_TOPIC: B256 =
    b256!("0x7fcf532c15f0a6db0bd6d0e038bea71d30d808c7d98cb3bf7268a95bf5081b65");

const WORD: usize = 32;
const LOGGED_MOVES: &str = "event_log.eip7708";

fn protocol() -> EthAddress {
    EthAddress::from(address!("0xfffffffffffffffffffffffffffffffffffffffe"))
}

fn pair_of(log: &EthLog, topic: B256) -> Option<(EthAddress, EthAddress, U256)> {
    let topics = log.topics();
    if topics.first() != Some(&topic) || topics.len() != 3 || log.data().len() != WORD {
        return None;
    }
    Some((
        EthAddress::from_word(topics[1]),
        EthAddress::from_word(topics[2]),
        U256::from_be_slice(log.data()),
    ))
}

pub fn transfer_of(log: &EthLog) -> Option<(EthAddress, EthAddress, U256)> {
    if is_native(log) {
        return None;
    }
    pair_of(log, TRANSFER_TOPIC)
}

pub fn approval_of(log: &EthLog) -> Option<(EthAddress, EthAddress, U256)> {
    pair_of(log, APPROVAL_TOPIC)
}

pub fn wrapping_of(log: &EthLog, topic: B256) -> Option<(EthAddress, U256)> {
    let topics = log.topics();
    if topics.first() != Some(&topic) || topics.len() != 2 || log.data().len() != WORD {
        return None;
    }
    Some((
        EthAddress::from_word(topics[1]),
        U256::from_be_slice(log.data()),
    ))
}

pub fn is_native(log: &EthLog) -> bool {
    *log.address() == protocol() && log.topics().first() == Some(&TRANSFER_TOPIC)
}

pub fn sourced_moves(tx: &EthTx, receipt: &EthReceipt) -> Option<SourcedMoves> {
    Some(SourcedMoves {
        moves: inner_moves(tx, receipt)?,
        source: TagSource::new(SourceKind::Provider, LOGGED_MOVES, 1),
    })
}

pub fn inner_moves(tx: &EthTx, receipt: &EthReceipt) -> Option<Vec<NativeMove>> {
    let mut logged = receipt
        .logs()
        .iter()
        .filter(|log| is_native(log))
        .peekable();
    logged.peek()?;
    let mut moves = logged
        .map(|log| {
            pair_of(log, TRANSFER_TOPIC).map(|(from, to, amount)| NativeMove { from, to, amount })
        })
        .collect::<Option<Vec<_>>>()?;
    let own = NativeMove {
        from: *tx.from(),
        to: *tx.to().or(receipt.contract_address())?,
        amount: tx.amount(),
    };
    if moves.first() == Some(&own) {
        moves.remove(0);
    }
    Some(moves)
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, TxHash};

    use super::*;

    fn account(byte: u8) -> EthAddress {
        EthAddress::from([byte; 20])
    }

    fn log(emitter: EthAddress, from: u8, to: u8, amount: u64) -> EthLog {
        EthLog::new(
            emitter,
            vec![
                TRANSFER_TOPIC,
                account(from).address().into_word(),
                account(to).address().into_word(),
            ],
            Bytes::from(U256::from(amount).to_be_bytes::<32>().to_vec()),
        )
    }

    fn call(amount: u64) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(1))
            .block_number(1)
            .timestamp(1)
            .amount(U256::from(amount))
            .from(account(1))
            .to(account(2))
            .data(Bytes::from_static(&[1, 2, 3, 4]))
            .build()
    }

    fn step(from: u8, to: u8, amount: u64) -> NativeMove {
        NativeMove {
            from: account(from),
            to: account(to),
            amount: U256::from(amount),
        }
    }

    #[test]
    fn a_logged_coin_transfer_is_not_a_token() {
        assert!(transfer_of(&log(protocol(), 1, 2, 5)).is_none());
        assert!(transfer_of(&log(account(9), 1, 2, 5)).is_some());
    }

    #[test]
    fn the_value_of_the_transaction_is_not_an_inner_move() {
        let receipt = EthReceipt::new(
            true,
            None,
            vec![
                log(protocol(), 1, 2, 7),
                log(account(9), 1, 2, 100),
                log(protocol(), 2, 3, 7),
            ],
        );
        assert_eq!(inner_moves(&call(7), &receipt), Some(vec![step(2, 3, 7)]));
    }

    #[test]
    fn an_inner_move_is_kept_when_the_transaction_carries_nothing() {
        let receipt = EthReceipt::new(true, None, vec![log(protocol(), 2, 1, 7)]);
        assert_eq!(inner_moves(&call(0), &receipt), Some(vec![step(2, 1, 7)]));
    }

    #[test]
    fn without_such_logs_nothing_is_claimed() {
        let receipt = EthReceipt::new(true, None, vec![log(account(9), 1, 2, 100)]);
        assert_eq!(inner_moves(&call(7), &receipt), None);
    }

    #[test]
    fn an_unreadable_log_claims_nothing() {
        let broken = EthLog::new(protocol(), vec![TRANSFER_TOPIC], Bytes::new());
        let receipt = EthReceipt::new(true, None, vec![broken]);
        assert_eq!(inner_moves(&call(7), &receipt), None);
    }
}
