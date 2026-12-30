use domain::{
    chain::{Bucket, TxRef},
    eth::{
        ContractAction, EthAddress, Interaction, InteractionKind, MinedTx, graph::NativeTransfer,
    },
};

use crate::{
    eth::logs::{DEPOSIT_TOPIC, WITHDRAWAL_TOPIC, transfer_of, wrapping_of},
    taint::{Asset, Conversion, Moment, Move, MoveKind, SYNTHETIC_SLOT, TxFlow},
};

pub fn read(
    chain: u64,
    mined: &MinedTx,
    interactions: &[Interaction],
    wrapped_native: Option<&EthAddress>,
) -> Option<TxFlow> {
    let tx = mined.tx();
    let receipt = mined.receipt();
    if !receipt.succeeded() || tx.action().is_some() {
        return None;
    }

    let place = |address: &EthAddress| Bucket::of_eth(chain, address);
    let token = |address: &EthAddress| Asset::of_eth(chain, address);
    let sender = *tx.from();
    let mut flow = TxFlow {
        meta: Moment {
            tx: TxRef::of_hash(chain, tx.tx_hash()),
            height: tx.block_number(),
            time: tx.timestamp(),
        },
        senders: vec![place(&sender)],
        moves: Vec::new(),
        conversions: Vec::new(),
    };

    if let Some(asset) = tx.asset() {
        let to = *tx.to()?;
        flow.moves.push(Move {
            slot: 0,
            kind: MoveKind::Issued,
            asset: Asset::issued(chain, asset.id()),
            from: place(&sender),
            to: place(&to),
            amount: tx.amount(),
        });
        return Some(flow);
    }

    let mut synthetic = SYNTHETIC_SLOT;
    let mut next_synthetic = || {
        let slot = synthetic;
        synthetic = synthetic.saturating_add(1);
        slot
    };

    let receiver = tx.to().or(receipt.contract_address()).copied();
    if let Some(to) = receiver
        && !tx.amount().is_zero()
    {
        let plain = tx.to().is_some() && tx.data().is_empty() && to != EthAddress::ZERO;
        let sent = (0u32..).zip(interactions).find_map(|(slot, interaction)| {
            matches!(
                interaction.kind(),
                InteractionKind::NativeTransfer(native) if !native.is_inner()
            )
            .then_some(slot)
        });
        flow.moves.push(Move {
            slot: sent
                .or(plain.then_some(0))
                .unwrap_or_else(&mut next_synthetic),
            kind: MoveKind::Value,
            asset: Asset::native(chain),
            from: place(&sender),
            to: place(&to),
            amount: tx.amount(),
        });
    }

    let inner: Vec<(u32, &NativeTransfer)> = (0u32..)
        .zip(interactions)
        .filter_map(|(slot, interaction)| match interaction.kind() {
            InteractionKind::NativeTransfer(native) if native.is_inner() => Some((slot, native)),
            _ => None,
        })
        .collect();

    let mut transfers = 0u32;
    for log in receipt.logs() {
        if let Some((from, to, amount)) = transfer_of(log) {
            flow.moves.push(Move {
                slot: transfers,
                kind: MoveKind::Transfer,
                asset: token(log.address()),
                from: place(&from),
                to: place(&to),
                amount,
            });
            transfers += 1;
            continue;
        }

        let Some(weth) = wrapped_native.filter(|weth| *weth == log.address()) else {
            continue;
        };
        if let Some((holder, amount)) = wrapping_of(log, DEPOSIT_TOPIC) {
            if tx.to() != Some(weth) {
                flow.moves.push(Move {
                    slot: next_synthetic(),
                    kind: MoveKind::Wrap,
                    asset: Asset::native(chain),
                    from: place(&holder),
                    to: place(weth),
                    amount,
                });
            }
            flow.moves.push(Move {
                slot: next_synthetic(),
                kind: MoveKind::Wrap,
                asset: token(weth),
                from: place(weth),
                to: place(&holder),
                amount,
            });
            flow.conversions.push(Conversion {
                slot: SYNTHETIC_SLOT,
                pool: place(weth),
                asset_in: Asset::native(chain),
                asset_out: token(weth),
                amount_out: amount,
            });
        } else if let Some((holder, amount)) = wrapping_of(log, WITHDRAWAL_TOPIC) {
            flow.moves.push(Move {
                slot: next_synthetic(),
                kind: MoveKind::Unwrap,
                asset: token(weth),
                from: place(&holder),
                to: place(weth),
                amount,
            });
            flow.moves.push(Move {
                slot: next_synthetic(),
                kind: MoveKind::Unwrap,
                asset: Asset::native(chain),
                from: place(weth),
                to: place(&holder),
                amount,
            });
            flow.conversions.push(Conversion {
                slot: SYNTHETIC_SLOT,
                pool: place(weth),
                asset_in: token(weth),
                asset_out: Asset::native(chain),
                amount_out: amount,
            });
            if inner.is_empty() && holder != sender && tx.to() == Some(&holder) {
                flow.moves.push(Move {
                    slot: next_synthetic(),
                    kind: MoveKind::Payout,
                    asset: Asset::native(chain),
                    from: place(&holder),
                    to: place(&sender),
                    amount,
                });
            }
        }
    }

    for (slot, native) in inner {
        let wraps = wrapped_native.is_some_and(|weth| weth == native.from() || weth == native.to());
        if wraps {
            continue;
        }
        flow.moves.push(Move {
            slot,
            kind: MoveKind::Value,
            asset: Asset::native(chain),
            from: place(native.from()),
            to: place(native.to()),
            amount: native.amount(),
        });
    }

    for (slot, interaction) in (0u32..).zip(interactions) {
        if let InteractionKind::ContractInteraction {
            contract_interaction_type: ContractAction::Swap(swap),
            ..
        } = interaction.kind()
        {
            flow.conversions.push(Conversion {
                slot,
                pool: place(swap.pool().address()),
                asset_in: token(swap.token_in()),
                asset_out: token(swap.token_out()),
                amount_out: swap.amount_out(),
            });
        }
    }

    Some(flow)
}
