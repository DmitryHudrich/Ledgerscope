use std::collections::{HashMap, HashSet};

use alloy_primitives::{B256, U256};
use domain::eth::{
    EthAddress, EthLog, EthReceipt, EthTx, NativeMove, Swap, SwapExtra, SwapSettlement,
};

use crate::eth::logs::{
    DEPOSIT_TOPIC, TRANSFER_TOPIC, WITHDRAWAL_TOPIC, is_native, transfer_of, wrapping_of,
};

const NATIVE: EthAddress = EthAddress::ZERO;

#[derive(Default)]
struct Ledger {
    entries: HashMap<(EthAddress, EthAddress), Entry>,
}

#[derive(Clone, Copy, Default)]
struct Entry {
    got: U256,
    gave: U256,
}

impl Ledger {
    fn credit(&mut self, owner: EthAddress, asset: EthAddress, amount: U256) -> Option<()> {
        let entry = self.entries.entry((owner, asset)).or_default();
        entry.got = entry.got.checked_add(amount)?;
        Some(())
    }

    fn debit(&mut self, owner: EthAddress, asset: EthAddress, amount: U256) -> Option<()> {
        let entry = self.entries.entry((owner, asset)).or_default();
        entry.gave = entry.gave.checked_add(amount)?;
        Some(())
    }
}

fn topic(log: &EthLog) -> Option<&B256> {
    log.topics().first()
}

fn total(moves: impl Iterator<Item = U256>) -> Option<U256> {
    moves
        .into_iter()
        .try_fold(U256::ZERO, |sum, amount| sum.checked_add(amount))
}

fn final_output(
    swaps: &[Swap],
    token_in: EthAddress,
    gained: &[(EthAddress, EthAddress, U256)],
    wrapped_native: Option<&EthAddress>,
) -> Option<EthAddress> {
    let assets: HashSet<EthAddress> = gained.iter().map(|(_, asset, _)| *asset).collect();
    if let [(_, asset, _), ..] = gained
        && assets.len() == 1
    {
        return (*asset != token_in).then_some(*asset);
    }

    let plain = |asset: &EthAddress| {
        if wrapped_native == Some(asset) {
            NATIVE
        } else {
            *asset
        }
    };
    let spent: HashSet<EthAddress> = swaps.iter().map(|swap| plain(swap.token_in())).collect();
    let mut last = swaps
        .iter()
        .map(|swap| plain(swap.token_out()))
        .filter(|asset| !spent.contains(asset));
    let bought = last.next()?;
    if last.any(|other| other != bought) || bought == plain(&token_in) {
        return None;
    }
    let mut paid_out = assets.into_iter().filter(|asset| plain(asset) == bought);
    let found = paid_out.next()?;
    paid_out.next().is_none().then_some(found)
}

pub fn hides_native_moves(
    tx: &EthTx,
    receipt: &EthReceipt,
    swaps: &[Swap],
    wrapped_native: Option<&EthAddress>,
) -> bool {
    let Some(wrapped) = wrapped_native else {
        return false;
    };
    receipt.succeeded()
        && !swaps.is_empty()
        && (!tx.amount().is_zero()
            || swaps
                .iter()
                .flat_map(Swap::tokens)
                .any(|token| *token == NATIVE)
            || receipt
                .logs()
                .iter()
                .any(|log| log.address() == wrapped && topic(log) == Some(&WITHDRAWAL_TOPIC)))
}

pub fn settle(
    tx: &EthTx,
    receipt: &EthReceipt,
    swaps: &[Swap],
    wrapped_native: Option<&EthAddress>,
    moves: Option<&[NativeMove]>,
) -> Option<SwapSettlement> {
    if !receipt.succeeded() || swaps.is_empty() {
        return None;
    }

    let mut ledger = Ledger::default();
    if !tx.amount().is_zero() {
        wrapped_native?;
        ledger.debit(*tx.from(), NATIVE, tx.amount())?;
        ledger.credit(*tx.to()?, NATIVE, tx.amount())?;
    }

    let swapped: HashSet<EthAddress> = swaps.iter().flat_map(Swap::tokens).copied().collect();
    if swapped.contains(&NATIVE) && moves.is_none() {
        return None;
    }

    let mut wrapped_sum = U256::ZERO;
    let mut unwrapped_sum = U256::ZERO;
    for log in receipt.logs() {
        let Some(kind) = topic(log) else {
            continue;
        };
        if is_native(log) {
            continue;
        }
        if *kind == TRANSFER_TOPIC {
            let (from, to, amount) = transfer_of(log)?;
            ledger.debit(from, *log.address(), amount)?;
            ledger.credit(to, *log.address(), amount)?;
        } else if *kind == DEPOSIT_TOPIC || *kind == WITHDRAWAL_TOPIC {
            let wraps = wrapped_native == Some(log.address());
            if !wraps && !swapped.contains(log.address()) {
                continue;
            }
            if !wraps {
                return None;
            }
            if *kind == WITHDRAWAL_TOPIC {
                moves?;
                let (holder, amount) = wrapping_of(log, WITHDRAWAL_TOPIC)?;
                ledger.debit(holder, *log.address(), amount)?;
                ledger.credit(holder, NATIVE, amount)?;
                unwrapped_sum = unwrapped_sum.checked_add(amount)?;
                continue;
            }
            let (holder, amount) = wrapping_of(log, DEPOSIT_TOPIC)?;
            ledger.debit(holder, NATIVE, amount)?;
            ledger.credit(holder, *log.address(), amount)?;
            wrapped_sum = wrapped_sum.checked_add(amount)?;
        }
    }

    if let (Some(moves), Some(wrapped)) = (moves, wrapped_native) {
        let into = moves.iter().filter(|step| step.to == *wrapped);
        let out_of = moves.iter().filter(|step| step.from == *wrapped);
        if total(into.map(|step| step.amount))? != wrapped_sum
            || total(out_of.map(|step| step.amount))? != unwrapped_sum
        {
            return None;
        }
        for step in moves {
            if step.from != *wrapped && step.to != *wrapped {
                ledger.debit(step.from, NATIVE, step.amount)?;
                ledger.credit(step.to, NATIVE, step.amount)?;
            }
        }
    }

    for swap in swaps {
        let pool = *swap.pool().address();
        ledger.debit(pool, *swap.token_in(), swap.amount_in())?;
        ledger.credit(pool, *swap.token_out(), swap.amount_out())?;
    }

    let mut paid: Option<(EthAddress, EthAddress, U256)> = None;
    let mut gained: Vec<(EthAddress, EthAddress, U256)> = Vec::new();
    let pools: HashSet<EthAddress> = swaps.iter().map(|swap| *swap.pool().address()).collect();
    for ((owner, asset), entry) in ledger.entries {
        if entry.got == entry.gave {
            continue;
        }
        if owner == EthAddress::ZERO || pools.contains(&owner) {
            return None;
        }
        if entry.gave > entry.got {
            if paid.is_some() {
                return None;
            }
            paid = Some((owner, asset, entry.gave - entry.got));
        } else {
            gained.push((owner, asset, entry.got - entry.gave));
        }
    }

    let (payer, token_in, amount_in) = paid?;
    let token_out = final_output(swaps, token_in, &gained, wrapped_native)?;
    let mut received: Vec<(EthAddress, U256)> = Vec::new();
    let mut extras: Vec<SwapExtra> = Vec::new();
    for (recipient, token, amount) in gained {
        if token == token_out {
            received.push((recipient, amount));
        } else {
            extras.push(SwapExtra {
                recipient,
                token,
                amount,
            });
        }
    }
    if !extras.is_empty()
        && moves.is_none()
        && hides_native_moves(tx, receipt, swaps, wrapped_native)
    {
        return None;
    }
    extras.sort_by_key(|extra| (extra.token.hex(), extra.recipient.hex()));
    received.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.0.hex().cmp(&right.0.hex()))
    });
    let mut protocols: Vec<String> = Vec::new();
    for swap in swaps {
        let protocol = swap.pool().protocol();
        if !protocols.iter().any(|known| known == protocol) {
            protocols.push(protocol.to_owned());
        }
    }
    Some(
        SwapSettlement::new(payer, token_in, amount_in, token_out, received, protocols)
            .with_extras(extras),
    )
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, TxHash};
    use domain::eth::{PoolInfo, PoolKey, SwapFamily, TagSource};

    use super::*;

    const ALICE: u8 = 1;
    const BOB: u8 = 2;
    const ROUTER: u8 = 3;
    const POOL: u8 = 4;
    const OTHER_POOL: u8 = 5;
    const FEE: u8 = 77;
    const USDT: u8 = 10;
    const DAI: u8 = 11;
    const WETH: u8 = 12;

    fn address(byte: u8) -> EthAddress {
        EthAddress::from([byte; 20])
    }

    fn word(amount: u64) -> Bytes {
        Bytes::from(U256::from(amount).to_be_bytes::<32>().to_vec())
    }

    fn sent(token: u8, from: u8, to: u8, amount: u64) -> EthLog {
        EthLog::new(
            address(token),
            vec![
                TRANSFER_TOPIC,
                address(from).address().into_word(),
                address(to).address().into_word(),
            ],
            word(amount),
        )
    }

    fn wrapping(kind: B256, token: u8, holder: u8, amount: u64) -> EthLog {
        EthLog::new(
            address(token),
            vec![kind, address(holder).address().into_word()],
            word(amount),
        )
    }

    fn swap(pool: u8, token_in: u8, amount_in: u64, token_out: u8, amount_out: u64) -> Swap {
        let info = PoolInfo::new(
            PoolKey::new(address(pool), None),
            SwapFamily::UniswapV2,
            "Uniswap V2".to_owned(),
            vec![address(token_in), address(token_out)],
            Some(3000),
            None,
            TagSource::heuristic("test", 1),
        );
        Swap::new(
            info,
            address(token_in),
            U256::from(amount_in),
            address(token_out),
            U256::from(amount_out),
        )
    }

    fn settled(value: u64, logs: Vec<EthLog>, swaps: &[Swap]) -> Option<SwapSettlement> {
        settled_with(value, logs, swaps, None)
    }

    fn step(from: u8, to: u8, amount: u64) -> NativeMove {
        NativeMove {
            from: address(from),
            to: address(to),
            amount: U256::from(amount),
        }
    }

    fn settled_with(
        value: u64,
        logs: Vec<EthLog>,
        swaps: &[Swap],
        moves: Option<&[NativeMove]>,
    ) -> Option<SwapSettlement> {
        let tx = EthTx::builder()
            .tx_hash(TxHash::with_last_byte(1))
            .block_number(21_000_000)
            .timestamp(1_737_000_000)
            .amount(U256::from(value))
            .from(address(ALICE))
            .to(address(ROUTER))
            .data(Bytes::from_static(&[1, 2, 3, 4]))
            .build();
        settle(
            &tx,
            &EthReceipt::new(true, None, logs),
            swaps,
            Some(&address(WETH)),
            moves,
        )
    }

    fn received(settlement: &SwapSettlement) -> Vec<(EthAddress, U256)> {
        settlement.received().to_vec()
    }

    #[test]
    fn the_output_can_go_to_someone_else() {
        let found = settled(
            0,
            vec![sent(USDT, ALICE, POOL, 100), sent(DAI, POOL, BOB, 90)],
            &[swap(POOL, USDT, 100, DAI, 90)],
        )
        .unwrap();
        assert_eq!(found.payer(), &address(ALICE));
        assert_eq!(found.token_in(), &address(USDT));
        assert_eq!(found.amount_in(), U256::from(100));
        assert_eq!(found.token_out(), &address(DAI));
        assert_eq!(received(&found), vec![(address(BOB), U256::from(90))]);
    }

    #[test]
    fn a_route_through_a_router_and_two_pools_is_one_swap_back_to_the_payer() {
        let found = settled(
            0,
            vec![
                sent(USDT, ALICE, ROUTER, 100),
                sent(USDT, ROUTER, POOL, 100),
                sent(WETH, POOL, OTHER_POOL, 5),
                sent(DAI, OTHER_POOL, ROUTER, 90),
                sent(DAI, ROUTER, ALICE, 90),
            ],
            &[
                swap(POOL, USDT, 100, WETH, 5),
                swap(OTHER_POOL, WETH, 5, DAI, 90),
            ],
        )
        .unwrap();
        assert_eq!(found.payer(), &address(ALICE));
        assert_eq!(received(&found), vec![(address(ALICE), U256::from(90))]);
        assert_eq!(found.protocols(), ["Uniswap V2"]);
    }

    #[test]
    fn a_fee_taken_from_the_output_is_a_second_recipient() {
        let found = settled(
            0,
            vec![
                sent(USDT, ALICE, POOL, 100),
                sent(DAI, POOL, ROUTER, 90),
                sent(DAI, ROUTER, FEE, 1),
                sent(DAI, ROUTER, BOB, 89),
            ],
            &[swap(POOL, USDT, 100, DAI, 90)],
        )
        .unwrap();
        assert_eq!(
            received(&found),
            vec![
                (address(BOB), U256::from(89)),
                (address(FEE), U256::from(1)),
            ]
        );
    }

    #[test]
    fn native_input_counts_when_all_of_it_was_wrapped() {
        let logs = |wrapped| {
            vec![
                wrapping(DEPOSIT_TOPIC, WETH, ROUTER, wrapped),
                sent(WETH, ROUTER, POOL, wrapped),
                sent(DAI, POOL, BOB, 90),
            ]
        };
        let found = settled(5, logs(5), &[swap(POOL, WETH, 5, DAI, 90)]).unwrap();
        assert_eq!(found.payer(), &address(ALICE));
        assert_eq!(found.token_in(), &EthAddress::ZERO);
        assert_eq!(found.amount_in(), U256::from(5));
        assert!(settled(6, logs(5), &[swap(POOL, WETH, 5, DAI, 90)]).is_none());
    }

    #[test]
    fn native_output_leaves_no_trace_in_the_logs() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(WETH, POOL, ROUTER, 5),
            wrapping(WITHDRAWAL_TOPIC, WETH, ROUTER, 5),
        ];
        assert!(settled(0, logs, &[swap(POOL, USDT, 100, WETH, 5)]).is_none());
    }

    #[test]
    fn native_output_goes_to_whoever_the_inner_moves_name() {
        let logs = || {
            vec![
                sent(USDT, ALICE, POOL, 100),
                sent(WETH, POOL, ROUTER, 5),
                wrapping(WITHDRAWAL_TOPIC, WETH, ROUTER, 5),
            ]
        };
        let swaps = [swap(POOL, USDT, 100, WETH, 5)];
        let found = settled_with(
            0,
            logs(),
            &swaps,
            Some(&[step(WETH, ROUTER, 5), step(ROUTER, BOB, 5)]),
        )
        .unwrap();
        assert_eq!(found.payer(), &address(ALICE));
        assert_eq!(found.token_out(), &EthAddress::ZERO);
        assert_eq!(received(&found), vec![(address(BOB), U256::from(5))]);
    }

    #[test]
    fn a_pool_that_trades_the_native_coin_itself_settles_by_inner_moves() {
        let logs = vec![sent(USDT, ALICE, POOL, 100)];
        let swaps = [swap(POOL, USDT, 100, 0, 5)];
        assert!(settled(0, logs.clone(), &swaps).is_none());
        let found = settled_with(
            0,
            logs,
            &swaps,
            Some(&[step(POOL, ROUTER, 5), step(ROUTER, ALICE, 5)]),
        )
        .unwrap();
        assert_eq!(found.token_out(), &EthAddress::ZERO);
        assert_eq!(received(&found), vec![(address(ALICE), U256::from(5))]);

        let paid = settled_with(
            5,
            vec![sent(USDT, POOL, ALICE, 100)],
            &[swap(POOL, 0, 5, USDT, 100)],
            Some(&[step(ROUTER, POOL, 5)]),
        )
        .unwrap();
        assert_eq!(paid.token_in(), &EthAddress::ZERO);
        assert_eq!(paid.amount_in(), U256::from(5));
    }

    #[test]
    fn inner_moves_that_miss_the_unwrap_prove_nothing() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(WETH, POOL, ROUTER, 5),
            wrapping(WITHDRAWAL_TOPIC, WETH, ROUTER, 5),
        ];
        let swaps = [swap(POOL, USDT, 100, WETH, 5)];
        assert!(settled_with(0, logs.clone(), &swaps, Some(&[])).is_none());
        assert!(settled_with(0, logs, &swaps, Some(&[step(ROUTER, BOB, 5)])).is_none());
    }

    #[test]
    fn change_returned_to_the_payer_lowers_what_was_paid() {
        let logs = vec![
            wrapping(DEPOSIT_TOPIC, WETH, ROUTER, 5),
            sent(WETH, ROUTER, POOL, 5),
            sent(DAI, POOL, BOB, 90),
        ];
        let swaps = [swap(POOL, WETH, 5, DAI, 90)];
        let moves = [step(ROUTER, WETH, 5), step(ROUTER, ALICE, 2)];
        let found = settled_with(7, logs, &swaps, Some(&moves)).unwrap();
        assert_eq!(found.amount_in(), U256::from(5));
    }

    #[test]
    fn a_service_paid_from_the_same_native_amount_is_an_extra_recipient() {
        let logs = || {
            vec![
                wrapping(DEPOSIT_TOPIC, WETH, ROUTER, 98),
                sent(WETH, ROUTER, POOL, 98),
                sent(DAI, POOL, ALICE, 90),
            ]
        };
        let swaps = [swap(POOL, WETH, 98, DAI, 90)];
        assert!(settled(100, logs(), &swaps).is_none());

        let moves = [step(ROUTER, FEE, 2), step(ROUTER, WETH, 98)];
        let found = settled_with(100, logs(), &swaps, Some(&moves)).unwrap();
        assert_eq!(found.amount_in(), U256::from(100));
        assert_eq!(received(&found), vec![(address(ALICE), U256::from(90))]);
        assert_eq!(
            found.extras(),
            &[SwapExtra {
                recipient: address(FEE),
                token: EthAddress::ZERO,
                amount: U256::from(2),
            }]
        );
    }

    #[test]
    fn a_leftover_of_the_middle_token_is_an_extra_and_not_the_output() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(WETH, POOL, ROUTER, 50),
            sent(WETH, ROUTER, OTHER_POOL, 49),
            sent(DAI, OTHER_POOL, ALICE, 90),
            sent(WETH, ROUTER, ALICE, 1),
        ];
        let swaps = [
            swap(POOL, USDT, 100, WETH, 50),
            swap(OTHER_POOL, WETH, 49, DAI, 90),
        ];
        let found = settled(0, logs, &swaps).unwrap();
        assert_eq!(found.token_out(), &address(DAI));
        assert_eq!(received(&found), vec![(address(ALICE), U256::from(90))]);
        assert_eq!(
            found.extras(),
            &[SwapExtra {
                recipient: address(ALICE),
                token: address(WETH),
                amount: U256::from(1),
            }]
        );
    }

    #[test]
    fn two_outputs_of_equal_standing_are_not_ranked() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(USDT, ALICE, OTHER_POOL, 100),
            sent(DAI, POOL, ALICE, 90),
            sent(WETH, OTHER_POOL, ALICE, 5),
        ];
        let swaps = [
            swap(POOL, USDT, 100, DAI, 90),
            swap(OTHER_POOL, USDT, 100, WETH, 5),
        ];
        assert!(settled(0, logs, &swaps).is_none());
    }

    #[test]
    fn an_unwrap_of_a_coin_the_chain_does_not_list_is_noticed() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(DAI, POOL, ROUTER, 5),
            wrapping(WITHDRAWAL_TOPIC, DAI, ROUTER, 5),
        ];
        assert!(settled(0, logs, &[swap(POOL, USDT, 100, DAI, 5)]).is_none());
    }

    #[test]
    fn two_payers_cannot_be_told_apart() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 60),
            sent(USDT, BOB, POOL, 40),
            sent(DAI, POOL, ALICE, 54),
            sent(DAI, POOL, BOB, 36),
        ];
        assert!(settled(0, logs, &[swap(POOL, USDT, 100, DAI, 90)]).is_none());
    }

    #[test]
    fn a_pool_that_does_not_add_up_is_not_trusted() {
        let logs = vec![sent(USDT, ALICE, POOL, 100), sent(DAI, POOL, BOB, 90)];
        assert!(settled(0, logs, &[swap(POOL, USDT, 99, DAI, 90)]).is_none());
    }

    #[test]
    fn a_hop_through_an_unknown_pool_is_not_guessed() {
        let logs = vec![
            sent(USDT, ALICE, POOL, 100),
            sent(WETH, POOL, OTHER_POOL, 5),
            sent(DAI, OTHER_POOL, ALICE, 90),
        ];
        assert!(settled(0, logs, &[swap(POOL, USDT, 100, WETH, 5)]).is_none());
    }

    #[test]
    fn a_transfer_of_an_unusual_shape_stops_the_count() {
        let odd = EthLog::new(address(99), vec![TRANSFER_TOPIC], word(1));
        let logs = vec![odd, sent(USDT, ALICE, POOL, 100), sent(DAI, POOL, BOB, 90)];
        assert!(settled(0, logs, &[swap(POOL, USDT, 100, DAI, 90)]).is_none());
    }
}
