use std::{fmt, io, sync::Arc};

use alloy_primitives::{B256, U256};

use domain::eth::{
    EthAddress, EthLog, EthReceipt, EthTx, MinedTx, SourceKind, Swap, SwapSettlement, TagSource,
    Wrapping,
    graph::{AssetTransfer, ContractAction, Interaction, InteractionKind, NativeTransfer},
};

use crate::eth::{
    logs::{
        self, APPROVAL_TOPIC, DEPOSIT_TOPIC, TRANSFER_TOPIC, WITHDRAWAL_TOPIC, approval_of,
        transfer_of, wrapping_of,
    },
    methods::{is_token_method, selector_of},
    native_moves::NativeMoves,
    ports::{PoolRegistry, SourcedMoves},
    settlement::{hides_native_moves, settle},
    swaps::decode_swap,
};

const DEPOSIT_EVENT: &str = "contract_event.deposit";
const WITHDRAWAL_EVENT: &str = "contract_event.withdrawal";

#[derive(Debug)]
pub enum ClassificateError {
    InvariantNarushen,
    ReceiptMissing,
    Rpc(io::Error),
}

impl fmt::Display for ClassificateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClassificateError::InvariantNarushen => write!(f, "transaction broke its own shape"),
            ClassificateError::ReceiptMissing => write!(f, "node knows no receipt for it"),
            ClassificateError::Rpc(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ClassificateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ClassificateError::Rpc(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct FulliestEthTxClassificator {
    pools: Option<Arc<dyn PoolRegistry>>,
    wrapped_native: Option<EthAddress>,
    native_moves: Option<NativeMoves>,
    only_swap_moves: bool,
}

enum InnerMoves {
    NotAsked,
    Known(Arc<SourcedMoves>),
    Unknown,
}

impl FulliestEthTxClassificator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_pools(pools: Arc<dyn PoolRegistry>, wrapped_native: Option<EthAddress>) -> Self {
        Self {
            pools: Some(pools),
            wrapped_native,
            native_moves: None,
            only_swap_moves: false,
        }
    }

    pub fn with_native_moves(self, native_moves: NativeMoves) -> Self {
        Self {
            native_moves: Some(native_moves),
            ..self
        }
    }

    pub fn only_swap_moves(self, only: bool) -> Self {
        Self {
            only_swap_moves: only,
            ..self
        }
    }

    async fn inner_moves(&self, tx: &EthTx, receipt: &EthReceipt, swaps: &[Swap]) -> InnerMoves {
        if !receipt.succeeded() {
            return InnerMoves::NotAsked;
        }
        if let Some(moves) = logs::sourced_moves(tx, receipt) {
            return InnerMoves::Known(Arc::new(moves));
        }
        let Some(source) = self.native_moves.as_ref() else {
            return InnerMoves::NotAsked;
        };
        let needed = hides_native_moves(tx, receipt, swaps, self.wrapped_native.as_ref())
            || (!self.only_swap_moves && !is_plain_token_call(tx, receipt));
        if !needed {
            return InnerMoves::NotAsked;
        }
        match source.of(tx.tx_hash(), tx.block_number()).await {
            Some(moves) => InnerMoves::Known(moves),
            None => InnerMoves::Unknown,
        }
    }

    fn settlement_of(
        &self,
        tx: &EthTx,
        receipt: &EthReceipt,
        swaps: &[Swap],
        moves: &InnerMoves,
    ) -> Option<SwapSettlement> {
        let wrapped = self.wrapped_native.as_ref();
        if let Some(found) = settle(tx, receipt, swaps, wrapped, None) {
            return Some(found);
        }
        let InnerMoves::Known(moves) = moves else {
            return None;
        };
        if !hides_native_moves(tx, receipt, swaps, wrapped) {
            return None;
        }
        settle(tx, receipt, swaps, wrapped, Some(&moves.moves))
    }

    async fn swaps_of(&self, receipt: &EthReceipt) -> Vec<Swap> {
        let Some(pools) = self.pools.as_ref() else {
            return Vec::new();
        };

        let decoded: Vec<_> = receipt.logs().iter().filter_map(decode_swap).collect();
        if decoded.is_empty() {
            return Vec::new();
        }

        let candidates: Vec<_> = decoded.iter().map(|swap| *swap.candidate()).collect();
        let known = pools.resolve(&candidates).await;

        decoded
            .iter()
            .filter_map(|swap| {
                let pool = known.get(swap.candidate().key())?;
                let oriented = swap.flow().orient(pool.tokens())?;

                Some(Swap::new(
                    pool.clone(),
                    oriented.token_in,
                    oriented.amount_in,
                    oriented.token_out,
                    oriented.amount_out,
                ))
            })
            .collect()
    }
}

struct Erc20Transfer {
    token: EthAddress,
    from: EthAddress,
    to: EthAddress,
    amount: U256,
}

fn decode_erc20_transfer(log: &EthLog) -> Option<Erc20Transfer> {
    let (from, to, amount) = transfer_of(log)?;
    Some(Erc20Transfer {
        token: *log.address(),
        from,
        to,
        amount,
    })
}

fn wrappings_of(receipt: &EthReceipt, wrapped_native: Option<&EthAddress>) -> Vec<ContractAction> {
    let Some(wrapped) = wrapped_native.filter(|_| receipt.succeeded()) else {
        return Vec::new();
    };
    let told = |log: &EthLog, topic: B256, event: &str| {
        let (holder, amount) = wrapping_of(log, topic)?;
        (!amount.is_zero()).then(|| Wrapping {
            token: *wrapped,
            holder,
            amount,
            source: TagSource::new(SourceKind::Provider, event, 1),
        })
    };
    receipt
        .logs()
        .iter()
        .filter(|log| log.address() == wrapped)
        .filter_map(|log| {
            told(log, DEPOSIT_TOPIC, DEPOSIT_EVENT)
                .map(ContractAction::Wrap)
                .or_else(|| {
                    told(log, WITHDRAWAL_TOPIC, WITHDRAWAL_EVENT).map(ContractAction::Unwrap)
                })
        })
        .collect()
}

fn is_plain_token_call(tx: &EthTx, receipt: &EthReceipt) -> bool {
    tx.amount().is_zero()
        && selector_of(tx.data()).is_some_and(|selector| is_token_method(&selector))
        && receipt.logs().iter().all(|log| {
            Some(log.address()) == tx.to()
                && log
                    .topics()
                    .first()
                    .is_some_and(|topic| *topic == TRANSFER_TOPIC || *topic == APPROVAL_TOPIC)
        })
}

fn inner_transfers(found: &SourcedMoves) -> impl Iterator<Item = NativeTransfer> + '_ {
    found
        .moves
        .iter()
        .filter(|step| !step.amount.is_zero())
        .map(|step| {
            NativeTransfer::inner(step.from, step.to, step.amount).told_by(found.source.clone())
        })
}

struct Approval {
    token: EthAddress,
    owner: EthAddress,
    spender: EthAddress,
    amount: U256,
}

fn decode_approval(log: &EthLog) -> Option<Approval> {
    let (owner, spender, amount) = approval_of(log)?;
    (spender != EthAddress::ZERO).then(|| Approval {
        token: *log.address(),
        owner,
        spender,
        amount,
    })
}

fn approvals_of(receipt: &EthReceipt, transfers: &[Erc20Transfer]) -> Vec<Approval> {
    let mut found: Vec<Approval> = Vec::new();
    for approval in receipt.logs().iter().filter_map(decode_approval) {
        let spent = transfers
            .iter()
            .any(|moved| moved.token == approval.token && moved.from == approval.owner);
        if spent && approval.amount != U256::MAX {
            continue;
        }
        found.retain(|known| {
            (known.token, known.owner, known.spender)
                != (approval.token, approval.owner, approval.spender)
        });
        found.push(approval);
    }
    found
}

#[async_trait::async_trait]
pub trait EthTxClassificator: Send + Sync {
    async fn classificate(&self, mined: MinedTx) -> Result<Vec<Interaction>, ClassificateError>;
}

#[async_trait::async_trait]
impl EthTxClassificator for FulliestEthTxClassificator {
    async fn classificate(&self, mined: MinedTx) -> Result<Vec<Interaction>, ClassificateError> {
        let (tx, receipt) = mined.into_parts();

        if let Some(action) = tx.action() {
            return Ok(vec![Interaction::new(
                receipt,
                InteractionKind::SystemAction {
                    action: action.to_owned(),
                    from: *tx.from(),
                    to: tx.to().copied(),
                    amount: tx.amount(),
                },
            )]);
        }

        if tx.asset().is_some() {
            let transfer =
                AssetTransfer::try_from(tx).map_err(|_| ClassificateError::InvariantNarushen)?;

            return Ok(vec![Interaction::new(
                receipt,
                InteractionKind::AssetTransfer(transfer),
            )]);
        }

        if tx.to() == Some(&EthAddress::ZERO) {
            return Ok(vec![Interaction::new(receipt, InteractionKind::Protocol)]);
        }

        let Some(contract_address) = tx.to().copied() else {
            let deployed = receipt
                .contract_address()
                .copied()
                .ok_or(ClassificateError::InvariantNarushen)?;

            return Ok(vec![Interaction::new(
                receipt,
                InteractionKind::ContractDeployment {
                    contract_address: deployed,
                    deployer: *tx.from(),
                },
            )]);
        };

        let interactor = *tx.from();
        let wrappings = wrappings_of(&receipt, self.wrapped_native.as_ref())
            .into_iter()
            .map(|action| InteractionKind::ContractInteraction {
                contract_address,
                interactor,
                contract_interaction_type: action,
            });

        if tx.data().is_empty() {
            let forwarded = if receipt.succeeded() {
                logs::sourced_moves(&tx, &receipt)
            } else {
                None
            };
            let transfer =
                NativeTransfer::try_from(tx).map_err(|_| ClassificateError::InvariantNarushen)?;

            return Ok(std::iter::once(transfer)
                .chain(forwarded.iter().flat_map(inner_transfers))
                .map(InteractionKind::NativeTransfer)
                .chain(wrappings)
                .map(|kind| Interaction::new(receipt.clone(), kind))
                .collect());
        }

        let transfers: Vec<Erc20Transfer> = receipt
            .logs()
            .iter()
            .filter_map(decode_erc20_transfer)
            .collect();

        let swaps = self.swaps_of(&receipt).await;
        let moves = self.inner_moves(&tx, &receipt, &swaps).await;
        let settlement = self
            .settlement_of(&tx, &receipt, &swaps, &moves)
            .map(Arc::new);
        let approvals = approvals_of(&receipt, &transfers);

        let direct_approval = approvals
            .iter()
            .any(|approval| approval.token == contract_address);
        let call = (transfers.is_empty() && swaps.is_empty() && !direct_approval).then(|| {
            ContractAction::Other {
                selector: selector_of(tx.data()),
            }
        });

        let mut natives = Vec::new();
        if receipt.succeeded() {
            if !tx.amount().is_zero() {
                natives.push(NativeTransfer::new(
                    interactor,
                    contract_address,
                    tx.amount(),
                ));
            }
            if let InnerMoves::Known(moves) = &moves {
                natives.extend(inner_transfers(moves));
            }
        }
        let inner_unknown = matches!(moves, InnerMoves::Unknown);

        let transfer_actions =
            transfers
                .into_iter()
                .map(|transfer| ContractAction::Erc20Transfer {
                    token: transfer.token,
                    from: transfer.from,
                    to: transfer.to,
                    amount: transfer.amount,
                });
        let swap_actions = swaps.into_iter().map(ContractAction::Swap);

        let approval_actions = approvals
            .into_iter()
            .map(|approval| ContractAction::Approval {
                token: approval.token,
                owner: approval.owner,
                spender: approval.spender,
                amount: approval.amount,
            });

        let interactions = transfer_actions
            .chain(swap_actions)
            .chain(call)
            .chain(approval_actions)
            .map(|action| InteractionKind::ContractInteraction {
                contract_address,
                interactor,
                contract_interaction_type: action,
            })
            .chain(natives.into_iter().map(InteractionKind::NativeTransfer))
            .chain(wrappings)
            .map(|kind| {
                Interaction::new(receipt.clone(), kind)
                    .settled(settlement.clone())
                    .with_inner_unknown(inner_unknown)
            })
            .collect();

        Ok(interactions)
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{B256, Bytes, TxHash};
    use domain::eth::{IssuedAsset, SourceKind, TagSource};

    use crate::eth::ports::{FoundMoves, NativeMoveSource};

    use super::*;

    const TRANSFER_SELECTOR: [u8; 4] = [0xa9, 0x05, 0x9c, 0xbb];

    fn address(last_byte: u8) -> EthAddress {
        EthAddress::from([last_byte; 20])
    }

    fn transfer_log(token: EthAddress, from: EthAddress, to: EthAddress, amount: u64) -> EthLog {
        EthLog::new(
            token,
            vec![
                TRANSFER_TOPIC,
                from.address().into_word(),
                to.address().into_word(),
            ],
            Bytes::from(U256::from(amount).to_be_bytes::<32>().to_vec()),
        )
    }

    #[tokio::test]
    async fn a_logged_coin_transfer_becomes_an_inner_transfer() {
        let system = EthAddress::from(alloy_primitives::address!(
            "0xfffffffffffffffffffffffffffffffffffffffe"
        ));
        let tx = EthTx::builder()
            .tx_hash(TxHash::with_last_byte(1))
            .block_number(1)
            .timestamp(1)
            .amount(U256::from(7))
            .from(address(1))
            .to(address(2))
            .data(Bytes::from_static(&[1, 2, 3, 4]))
            .build();
        let mined = MinedTx::new(
            tx,
            EthReceipt::new(
                true,
                None,
                vec![
                    transfer_log(system, address(1), address(2), 7),
                    transfer_log(system, address(2), address(3), 5),
                ],
            ),
        );

        let found = FulliestEthTxClassificator::new()
            .classificate(mined)
            .await
            .unwrap();
        let natives: Vec<(EthAddress, U256, bool)> = found
            .iter()
            .filter_map(|interaction| match interaction.kind() {
                InteractionKind::NativeTransfer(moved) => {
                    Some((*moved.to(), moved.amount(), moved.is_inner()))
                }
                _ => None,
            })
            .collect();

        assert_eq!(
            natives,
            [
                (address(2), U256::from(7), false),
                (address(3), U256::from(5), true)
            ]
        );
        assert!(found.iter().all(|interaction| !matches!(
            interaction.kind(),
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Erc20Transfer { .. },
                ..
            }
        )));
        assert!(found.iter().all(|interaction| !interaction.inner_unknown()));
    }

    fn call_tx(to: EthAddress) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(1))
            .block_number(21_000_000)
            .timestamp(1_737_000_000)
            .amount(U256::ZERO)
            .from(address(1))
            .to(to)
            .data(Bytes::from_static(&TRANSFER_SELECTOR))
            .build()
    }

    fn erc20_of(interaction: &Interaction) -> (EthAddress, EthAddress, U256) {
        match interaction.kind() {
            InteractionKind::ContractInteraction {
                contract_interaction_type:
                    ContractAction::Erc20Transfer {
                        from, to, amount, ..
                    },
                ..
            } => (*from, *to, *amount),
            other => panic!("expected an erc20 transfer, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn every_transfer_log_becomes_its_own_interaction() {
        let (token, alice, bob) = (address(9), address(1), address(2));
        let receipt = EthReceipt::new(
            true,
            None,
            vec![
                transfer_log(token, alice, bob, 10),
                transfer_log(token, bob, alice, 20),
            ],
        );

        let classificator = FulliestEthTxClassificator::new();
        let interactions = classificator
            .classificate(MinedTx::new(call_tx(token), receipt))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 2);
        assert_eq!(erc20_of(&interactions[0]), (alice, bob, U256::from(10)));
        assert_eq!(erc20_of(&interactions[1]), (bob, alice, U256::from(20)));
    }

    #[tokio::test]
    async fn a_log_that_is_not_a_transfer_never_makes_an_edge() {
        let (token, alice, bob) = (address(9), address(1), address(2));
        let noise = EthLog::new(token, vec![B256::with_last_byte(7)], Bytes::new());
        let receipt = EthReceipt::new(true, None, vec![noise, transfer_log(token, alice, bob, 10)]);

        let classificator = FulliestEthTxClassificator::new();
        let interactions = classificator
            .classificate(MinedTx::new(call_tx(token), receipt))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 1);
        assert_eq!(erc20_of(&interactions[0]), (alice, bob, U256::from(10)));
    }

    #[tokio::test]
    async fn a_logless_call_stays_a_single_other_interaction() {
        let classificator = FulliestEthTxClassificator::new();
        let interactions = classificator
            .classificate(MinedTx::new(
                call_tx(address(9)),
                EthReceipt::new(true, None, Vec::new()),
            ))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 1);
        assert!(matches!(
            interactions[0].kind(),
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Other { .. },
                ..
            }
        ));
    }

    fn plain_tx(asset: Option<IssuedAsset>, action: Option<&str>) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(2))
            .block_number(87_561_000)
            .timestamp(1_793_356_395)
            .amount(U256::from(4_444_u64))
            .from(address(1))
            .to(address(2))
            .data(Bytes::new())
            .maybe_asset(asset)
            .maybe_action(action.map(str::to_owned))
            .build()
    }

    #[tokio::test]
    async fn an_issued_asset_moves_as_its_own_transfer() {
        let asset = IssuedAsset::new("1005193".to_owned(), "USDD".to_owned(), 6);
        let interactions = FulliestEthTxClassificator::new()
            .classificate(MinedTx::new(
                plain_tx(Some(asset.clone()), None),
                EthReceipt::new(true, None, Vec::new()),
            ))
            .await
            .unwrap();

        match interactions[0].kind() {
            InteractionKind::AssetTransfer(transfer) => {
                assert_eq!(transfer.asset(), &asset);
                assert_eq!(transfer.amount(), U256::from(4_444_u64));
            }
            other => panic!("expected an asset transfer, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_system_action_is_never_mistaken_for_a_payment() {
        let interactions = FulliestEthTxClassificator::new()
            .classificate(MinedTx::new(
                plain_tx(None, Some("DelegateResourceContract")),
                EthReceipt::new(true, None, Vec::new()),
            ))
            .await
            .unwrap();

        assert!(matches!(
            interactions[0].kind(),
            InteractionKind::SystemAction { action, to: Some(_), .. } if action == "DelegateResourceContract"
        ));
    }

    struct FixedPools(Vec<domain::eth::PoolInfo>);

    #[async_trait::async_trait]
    impl PoolRegistry for FixedPools {
        async fn resolve(
            &self,
            wanted: &[domain::eth::PoolCandidate],
        ) -> std::collections::HashMap<domain::eth::PoolKey, domain::eth::PoolInfo> {
            self.0
                .iter()
                .filter(|pool| wanted.iter().any(|candidate| candidate.key() == pool.key()))
                .map(|pool| (*pool.key(), pool.clone()))
                .collect()
        }
    }

    fn v2_pool(pool: EthAddress) -> domain::eth::PoolInfo {
        domain::eth::PoolInfo::new(
            domain::eth::PoolKey::new(pool, None),
            domain::eth::SwapFamily::UniswapV2,
            "Uniswap V2".to_owned(),
            vec![address(10), address(11)],
            Some(3000),
            Some(address(99)),
            domain::eth::TagSource::heuristic("pool_registry.uniswap_v2", 1),
        )
    }

    fn v2_swap_log(pool: EthAddress, amounts: [u64; 4]) -> EthLog {
        let data: Vec<u8> = amounts
            .iter()
            .flat_map(|amount| U256::from(*amount).to_be_bytes::<32>())
            .collect();

        EthLog::new(
            pool,
            vec![
                *crate::eth::swaps::V2_SWAP,
                address(1).address().into_word(),
                address(2).address().into_word(),
            ],
            Bytes::from(data),
        )
    }

    #[tokio::test]
    async fn a_verified_swap_is_appended_after_the_transfers() {
        let pool = address(7);
        let receipt = EthReceipt::new(
            true,
            None,
            vec![
                transfer_log(address(10), address(1), pool, 100),
                transfer_log(address(11), pool, address(1), 40),
                v2_swap_log(pool, [100, 0, 0, 40]),
            ],
        );

        let classificator =
            FulliestEthTxClassificator::with_pools(Arc::new(FixedPools(vec![v2_pool(pool)])), None);
        let interactions = classificator
            .classificate(MinedTx::new(call_tx(address(9)), receipt))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 3);
        assert_eq!(
            erc20_of(&interactions[0]),
            (address(1), pool, U256::from(100))
        );
        assert_eq!(
            erc20_of(&interactions[1]),
            (pool, address(1), U256::from(40))
        );
        match interactions[2].kind() {
            InteractionKind::ContractInteraction {
                interactor,
                contract_interaction_type: ContractAction::Swap(swap),
                ..
            } => {
                assert_eq!(*interactor, address(1));
                assert_eq!(swap.token_in(), &address(10));
                assert_eq!(swap.amount_in(), U256::from(100));
                assert_eq!(swap.token_out(), &address(11));
                assert_eq!(swap.amount_out(), U256::from(40));
            }
            other => panic!("expected a swap, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_swap_event_of_an_unverified_pool_makes_no_edge() {
        let pool = address(7);
        let receipt = EthReceipt::new(true, None, vec![v2_swap_log(pool, [100, 0, 0, 40])]);

        let classificator =
            FulliestEthTxClassificator::with_pools(Arc::new(FixedPools(Vec::new())), None);
        let interactions = classificator
            .classificate(MinedTx::new(call_tx(address(9)), receipt))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 1);
        assert!(matches!(
            interactions[0].kind(),
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Other { .. },
                ..
            }
        ));
    }

    #[tokio::test]
    async fn without_a_registry_swaps_are_left_alone() {
        let pool = address(7);
        let receipt = EthReceipt::new(
            true,
            None,
            vec![
                transfer_log(address(10), address(1), pool, 100),
                v2_swap_log(pool, [100, 0, 0, 40]),
            ],
        );

        let interactions = FulliestEthTxClassificator::new()
            .classificate(MinedTx::new(call_tx(address(9)), receipt))
            .await
            .unwrap();

        assert_eq!(interactions.len(), 1);
    }

    const APPROVE_SELECTOR: [u8; 4] = [0x09, 0x5e, 0xa7, 0xb3];

    fn approval_log(token: u8, owner: u8, spender: u8, amount: U256) -> EthLog {
        EthLog::new(
            address(token),
            vec![
                APPROVAL_TOPIC,
                address(owner).address().into_word(),
                address(spender).address().into_word(),
            ],
            Bytes::from(amount.to_be_bytes::<32>().to_vec()),
        )
    }

    fn call(to: u8, amount: u64, data: &'static [u8]) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(1))
            .block_number(1)
            .timestamp(1)
            .amount(U256::from(amount))
            .from(address(1))
            .to(address(to))
            .data(Bytes::from_static(data))
            .build()
    }

    async fn kinds(tx: EthTx, receipt: EthReceipt) -> Vec<InteractionKind> {
        FulliestEthTxClassificator::new()
            .classificate(MinedTx::new(tx, receipt))
            .await
            .unwrap()
            .iter()
            .map(|found| found.kind().clone())
            .collect()
    }

    #[tokio::test]
    async fn an_approval_runs_from_the_owner_to_the_spender() {
        let receipt = EthReceipt::new(true, None, vec![approval_log(9, 1, 5, U256::MAX)]);
        let found = kinds(call(9, 0, &APPROVE_SELECTOR), receipt).await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].endpoints(), Some((&address(1), &address(5))));
    }

    #[tokio::test]
    async fn an_allowance_left_after_spending_is_not_a_new_approval() {
        let spending = |left: U256| {
            EthReceipt::new(
                true,
                None,
                vec![
                    approval_log(9, 2, 5, left),
                    transfer_log(address(9), address(2), address(3), 10),
                ],
            )
        };
        let found = kinds(call(9, 0, &TRANSFER_SELECTOR), spending(U256::from(7))).await;
        assert_eq!(found.len(), 1);
        let found = kinds(call(9, 0, &TRANSFER_SELECTOR), spending(U256::MAX)).await;
        assert_eq!(found.len(), 2);
    }

    #[tokio::test]
    async fn money_sent_along_with_a_call_is_a_transfer_too() {
        let sent = |ok: bool| {
            kinds(
                call(9, 500, &[0xd0, 0xe3, 0x0d, 0xb0]),
                EthReceipt::new(ok, None, Vec::new()),
            )
        };
        let found = sent(true).await;
        assert!(matches!(
            found[0],
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Other {
                    selector: Some([0xd0, 0xe3, 0x0d, 0xb0])
                },
                ..
            }
        ));
        assert!(matches!(
            &found[1],
            InteractionKind::NativeTransfer(native)
                if native.amount() == U256::from(500) && !native.is_inner()
        ));
        assert_eq!(sent(false).await.len(), 1);
    }

    #[derive(Default)]
    struct Counting(std::sync::atomic::AtomicUsize);

    #[async_trait::async_trait]
    impl NativeMoveSource for Counting {
        fn source(&self) -> TagSource {
            TagSource::new(SourceKind::Provider, "counting", 1)
        }

        async fn moves(
            &self,
            tx: &TxHash,
            _block: u64,
        ) -> Result<Option<Vec<FoundMoves>>, io::Error> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let moves = vec![domain::eth::NativeMove {
                from: address(9),
                to: address(1),
                amount: U256::from(5),
            }];
            Ok(Some(vec![FoundMoves {
                tx: *tx,
                moves,
                exact: true,
            }]))
        }
    }

    #[tokio::test]
    async fn inner_transfers_name_their_source_and_a_failed_call_is_not_asked_about() {
        let source = Arc::new(Counting::default());
        let classificator = FulliestEthTxClassificator::new()
            .with_native_moves(NativeMoves::of_sources(vec![source.clone()], None));
        let run = |ok: bool| {
            classificator.classificate(MinedTx::new(
                call(9, 0, &[1, 2, 3, 4]),
                EthReceipt::new(ok, None, Vec::new()),
            ))
        };

        assert_eq!(run(false).await.unwrap().len(), 1);
        assert_eq!(source.0.load(std::sync::atomic::Ordering::SeqCst), 0);

        let found = run(true).await.unwrap();
        assert!(matches!(
            found[1].kind(),
            InteractionKind::NativeTransfer(moved)
                if moved.is_inner() && moved.source().is_some_and(|source| source.name() == "counting")
        ));
    }

    fn wrapping_log(emitter: u8, topic: B256, holder: u8, amount: u64) -> EthLog {
        EthLog::new(
            address(emitter),
            vec![topic, address(holder).address().into_word()],
            Bytes::from(U256::from(amount).to_be_bytes::<32>().to_vec()),
        )
    }

    #[tokio::test]
    async fn wrapping_is_shown_last_and_only_for_the_wrapped_coin() {
        let (weth, fake) = (12, 13);
        let classificator = FulliestEthTxClassificator::with_pools(
            Arc::new(FixedPools(Vec::new())),
            Some(address(weth)),
        );
        let receipt = |ok: bool| {
            EthReceipt::new(
                ok,
                None,
                vec![
                    wrapping_log(weth, DEPOSIT_TOPIC, 9, 70),
                    wrapping_log(fake, DEPOSIT_TOPIC, 9, 71),
                    transfer_log(address(weth), address(9), address(3), 70),
                    wrapping_log(weth, WITHDRAWAL_TOPIC, 9, 30),
                    wrapping_log(weth, WITHDRAWAL_TOPIC, 9, 0),
                ],
            )
        };
        let run = |tx: EthTx, ok: bool| classificator.classificate(MinedTx::new(tx, receipt(ok)));

        let found = run(call(9, 70, &[1, 2, 3, 4]), true).await.unwrap();
        assert_eq!(found.len(), 4);
        assert_eq!(erc20_of(&found[0]).2, U256::from(70));
        assert!(matches!(
            found[1].kind(),
            InteractionKind::NativeTransfer(_)
        ));
        assert_eq!(found[2].endpoints(), Some((&address(9), &address(weth))));
        assert_eq!(found[3].endpoints(), Some((&address(weth), &address(9))));
        assert!(matches!(
            found[3].kind(),
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Unwrap(wrapping),
                ..
            } if wrapping.amount == U256::from(30)
                && wrapping.source.name() == "contract_event.withdrawal"
        ));

        let plain = run(call(weth, 70, &[]), true).await.unwrap();
        assert!(matches!(
            plain[0].kind(),
            InteractionKind::NativeTransfer(_)
        ));
        assert_eq!(plain.len(), 3);

        let failed = run(call(9, 70, &[1, 2, 3, 4]), false).await.unwrap();
        assert!(failed.iter().all(|line| !line.kind().is_wrapping()));
    }
}
