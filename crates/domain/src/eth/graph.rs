use std::sync::Arc;

use alloy_primitives::{TxHash, U256};

use crate::eth::{
    ActorHint, EthAddress, EthReceipt, EthTx, IssuedAsset, Swap, SwapSettlement, TagSource,
};

#[derive(Clone, Debug)]
pub struct Wrapping {
    pub token: EthAddress,
    pub holder: EthAddress,
    pub amount: U256,
    pub source: TagSource,
}

#[derive(Clone, Debug)]
pub enum ContractAction {
    Erc20Transfer {
        token: EthAddress,
        from: EthAddress,
        to: EthAddress,

        amount: U256,
    },
    Approval {
        token: EthAddress,
        owner: EthAddress,
        spender: EthAddress,

        amount: U256,
    },
    Swap(Swap),
    Wrap(Wrapping),
    Unwrap(Wrapping),
    Other {
        selector: Option<[u8; 4]>,
    },
}

#[derive(Clone, Debug)]
pub struct NativeTransfer {
    from: EthAddress,
    to: EthAddress,

    amount: U256,
    inner: bool,
    source: Option<TagSource>,
}

impl NativeTransfer {
    pub fn new(from: EthAddress, to: EthAddress, amount: U256) -> Self {
        Self {
            from,
            to,
            amount,
            inner: false,
            source: None,
        }
    }

    pub fn inner(from: EthAddress, to: EthAddress, amount: U256) -> Self {
        Self {
            inner: true,
            ..Self::new(from, to, amount)
        }
    }

    pub fn told_by(self, source: TagSource) -> Self {
        Self {
            source: Some(source),
            ..self
        }
    }

    pub fn source(&self) -> Option<&TagSource> {
        self.source.as_ref()
    }

    pub fn is_inner(&self) -> bool {
        self.inner
    }

    pub fn from(&self) -> &EthAddress {
        &self.from
    }

    pub fn to(&self) -> &EthAddress {
        &self.to
    }

    pub fn amount(&self) -> U256 {
        self.amount
    }
}

impl TryFrom<EthTx> for NativeTransfer {
    type Error = EthTx;

    fn try_from(tx: EthTx) -> Result<Self, Self::Error> {
        if tx.to.is_none() || !tx.data.is_empty() || tx.asset.is_some() || tx.action.is_some() {
            return Err(tx);
        }
        Ok(Self {
            from: tx.from,
            to: tx.to.unwrap(),
            amount: tx.amount,
            inner: false,
            source: None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct AssetTransfer {
    asset: IssuedAsset,
    from: EthAddress,
    to: EthAddress,

    amount: U256,
}

impl AssetTransfer {
    pub fn asset(&self) -> &IssuedAsset {
        &self.asset
    }

    pub fn from(&self) -> &EthAddress {
        &self.from
    }

    pub fn to(&self) -> &EthAddress {
        &self.to
    }

    pub fn amount(&self) -> U256 {
        self.amount
    }
}

impl TryFrom<EthTx> for AssetTransfer {
    type Error = EthTx;

    fn try_from(tx: EthTx) -> Result<Self, Self::Error> {
        let (Some(asset), Some(to)) = (tx.asset.clone(), tx.to) else {
            return Err(tx);
        };
        Ok(Self {
            asset,
            from: tx.from,
            to,
            amount: tx.amount,
        })
    }
}

#[derive(Clone, Debug)]
pub enum InteractionKind {
    Protocol,
    NativeTransfer(NativeTransfer),
    AssetTransfer(AssetTransfer),
    SystemAction {
        action: String,
        from: EthAddress,
        to: Option<EthAddress>,
        amount: U256,
    },
    ContractDeployment {
        contract_address: EthAddress,
        deployer: EthAddress,
    },
    ContractInteraction {
        contract_address: EthAddress,
        interactor: EthAddress,
        contract_interaction_type: ContractAction,
    },
}

impl InteractionKind {
    pub fn is_wrapping(&self) -> bool {
        matches!(
            self,
            InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Wrap(_) | ContractAction::Unwrap(_),
                ..
            }
        )
    }

    pub fn endpoints(&self) -> Option<(&EthAddress, &EthAddress)> {
        match self {
            InteractionKind::Protocol => None,
            InteractionKind::NativeTransfer(NativeTransfer { from, to, .. }) => Some((from, to)),
            InteractionKind::AssetTransfer(AssetTransfer { from, to, .. }) => Some((from, to)),
            InteractionKind::SystemAction { from, to, .. } => to.as_ref().map(|to| (from, to)),
            InteractionKind::ContractDeployment {
                contract_address,
                deployer,
            } => Some((deployer, contract_address)),
            InteractionKind::ContractInteraction {
                contract_address,
                interactor,
                contract_interaction_type,
            } => match contract_interaction_type {
                ContractAction::Erc20Transfer { from, to, .. } => Some((from, to)),
                ContractAction::Approval { owner, spender, .. } => Some((owner, spender)),
                ContractAction::Swap(swap) => Some((interactor, swap.pool().address())),
                ContractAction::Wrap(wrapping) => Some((&wrapping.holder, &wrapping.token)),
                ContractAction::Unwrap(wrapping) => Some((&wrapping.token, &wrapping.holder)),
                ContractAction::Other { .. } => Some((interactor, contract_address)),
            },
        }
    }

    pub fn actor_hints(&self) -> Vec<(EthAddress, ActorHint)> {
        match self {
            InteractionKind::Protocol => Vec::new(),
            InteractionKind::NativeTransfer(NativeTransfer {
                from, inner: true, ..
            }) => vec![(*from, ActorHint::Contract)],
            InteractionKind::NativeTransfer(NativeTransfer { from, .. })
            | InteractionKind::AssetTransfer(AssetTransfer { from, .. })
            | InteractionKind::SystemAction { from, .. } => vec![(*from, ActorHint::Eoa)],
            InteractionKind::ContractDeployment {
                contract_address,
                deployer,
            } => vec![
                (*deployer, ActorHint::Eoa),
                (*contract_address, ActorHint::Contract),
            ],
            InteractionKind::ContractInteraction {
                contract_address,
                interactor,
                contract_interaction_type,
            } => {
                let mut hints = vec![
                    (*interactor, ActorHint::Eoa),
                    (*contract_address, ActorHint::Contract),
                ];

                match contract_interaction_type {
                    ContractAction::Erc20Transfer { token, .. }
                    | ContractAction::Approval { token, .. } => {
                        hints.push((*token, ActorHint::Erc20));
                    }
                    ContractAction::Wrap(wrapping) | ContractAction::Unwrap(wrapping) => {
                        hints.push((wrapping.token, ActorHint::Erc20));
                    }
                    ContractAction::Swap(swap) => {
                        hints.push((*swap.pool().address(), ActorHint::Contract));
                        hints.extend(
                            swap.tokens()
                                .into_iter()
                                .filter(|token| **token != EthAddress::ZERO)
                                .map(|token| (*token, ActorHint::Erc20)),
                        );
                    }
                    ContractAction::Other { .. } => {}
                }

                hints
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Interaction {
    receipt: EthReceipt,
    kind: InteractionKind,
    settlement: Option<Arc<SwapSettlement>>,
    inner_unknown: bool,
}

impl Interaction {
    pub fn new(receipt: EthReceipt, kind: InteractionKind) -> Self {
        Self {
            receipt,
            kind,
            settlement: None,
            inner_unknown: false,
        }
    }

    pub fn with_inner_unknown(self, inner_unknown: bool) -> Self {
        Self {
            inner_unknown,
            ..self
        }
    }

    pub fn inner_unknown(&self) -> bool {
        self.inner_unknown
    }

    pub fn settled(self, settlement: Option<Arc<SwapSettlement>>) -> Self {
        Self { settlement, ..self }
    }

    pub fn settlement(&self) -> Option<&SwapSettlement> {
        self.settlement.as_deref()
    }

    pub fn receipt(&self) -> &EthReceipt {
        &self.receipt
    }

    pub fn kind(&self) -> &InteractionKind {
        &self.kind
    }

    pub fn endpoints(&self) -> Option<(&EthAddress, &EthAddress)> {
        self.kind.endpoints()
    }

    pub fn actor_hints(&self) -> Vec<(EthAddress, ActorHint)> {
        self.kind.actor_hints()
    }
}

#[derive(Clone, Debug)]
pub struct TxMeta {
    tx_hash: TxHash,
    block_number: u64,
    timestamp: u64,
}

impl TxMeta {
    pub fn tx_hash(&self) -> &TxHash {
        &self.tx_hash
    }

    pub fn block_number(&self) -> u64 {
        self.block_number
    }

    pub fn timestamp(&self) -> u64 {
        self.timestamp
    }
}

impl From<&EthTx> for TxMeta {
    fn from(tx: &EthTx) -> Self {
        Self {
            tx_hash: tx.tx_hash,
            block_number: tx.block_number,
            timestamp: tx.timestamp,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct InteractionId {
    tx_hash: TxHash,
    slot: u32,
}

impl InteractionId {
    pub fn new(tx_hash: TxHash, slot: u32) -> Self {
        Self { tx_hash, slot }
    }

    pub fn tx_hash(&self) -> &TxHash {
        &self.tx_hash
    }

    pub fn slot(&self) -> u32 {
        self.slot
    }
}

#[derive(Clone, Debug)]
pub struct InteractionEdge {
    meta: TxMeta,
    slot: u32,
    interaction: Interaction,
}

impl InteractionEdge {
    pub fn new(meta: TxMeta, slot: u32, interaction: Interaction) -> Self {
        Self {
            meta,
            slot,
            interaction,
        }
    }

    pub fn meta(&self) -> &TxMeta {
        &self.meta
    }

    pub fn slot(&self) -> u32 {
        self.slot
    }

    pub fn id(&self) -> InteractionId {
        InteractionId::new(self.meta.tx_hash, self.slot)
    }

    pub fn interaction(&self) -> &Interaction {
        &self.interaction
    }

    pub fn endpoints(&self) -> Option<(&EthAddress, &EthAddress)> {
        self.interaction.endpoints()
    }

    pub fn actor_hints(&self) -> Vec<(EthAddress, ActorHint)> {
        self.interaction.actor_hints()
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, TxHash};

    use super::*;
    use crate::eth::{EthReceipt, EthTx};

    fn tx(last_byte: u8) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(last_byte))
            .block_number(21_000_000)
            .timestamp(1_737_000_000)
            .amount(U256::from(1_u64))
            .from(EthAddress::from([1u8; 20]))
            .to(EthAddress::from([2u8; 20]))
            .data(Bytes::new())
            .build()
    }

    fn erc20_edge(tx: &EthTx, slot: u32, amount: u64) -> InteractionEdge {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::ContractInteraction {
                contract_address: EthAddress::from([3u8; 20]),
                interactor: EthAddress::from([1u8; 20]),
                contract_interaction_type: ContractAction::Erc20Transfer {
                    token: EthAddress::from([9u8; 20]),
                    from: EthAddress::from([1u8; 20]),
                    to: EthAddress::from([2u8; 20]),
                    amount: U256::from(amount),
                },
            },
        );

        InteractionEdge::new(TxMeta::from(tx), slot, interaction)
    }

    #[test]
    fn every_slot_of_one_tx_keeps_its_own_id() {
        let tx = tx(1);

        assert_ne!(erc20_edge(&tx, 0, 10).id(), erc20_edge(&tx, 1, 20).id());
    }

    #[test]
    fn the_same_slot_of_the_same_tx_is_the_same_edge() {
        let tx = tx(1);

        assert_eq!(erc20_edge(&tx, 0, 10).id(), erc20_edge(&tx, 0, 10).id());
    }

    #[test]
    fn two_txs_between_the_same_pair_stay_apart() {
        assert_ne!(
            erc20_edge(&tx(1), 0, 10).id(),
            erc20_edge(&tx(2), 0, 10).id()
        );
    }

    #[test]
    fn an_erc20_transfer_hangs_off_the_token_holders() {
        let edge = erc20_edge(&tx(1), 0, 10);
        let (from, to) = edge.endpoints().unwrap();

        assert_eq!(from, &EthAddress::from([1u8; 20]));
        assert_eq!(to, &EthAddress::from([2u8; 20]));
    }

    #[test]
    fn a_protocol_interaction_has_no_endpoints() {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::Protocol,
        );
        let edge = InteractionEdge::new(TxMeta::from(&tx(1)), 0, interaction);

        assert!(edge.endpoints().is_none());
    }

    #[test]
    fn an_erc20_transfer_points_at_the_token_behind_it() {
        let hints = erc20_edge(&tx(1), 0, 10).actor_hints();

        assert_eq!(
            hints,
            vec![
                (EthAddress::from([1u8; 20]), ActorHint::Eoa),
                (EthAddress::from([3u8; 20]), ActorHint::Contract),
                (EthAddress::from([9u8; 20]), ActorHint::Erc20),
            ]
        );
    }

    #[test]
    fn a_protocol_interaction_tells_nothing_about_anyone() {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::Protocol,
        );

        assert!(
            InteractionEdge::new(TxMeta::from(&tx(1)), 0, interaction)
                .actor_hints()
                .is_empty()
        );
    }

    #[test]
    fn a_deployment_names_a_wallet_and_a_contract() {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::ContractDeployment {
                contract_address: EthAddress::from([7u8; 20]),
                deployer: EthAddress::from([1u8; 20]),
            },
        );

        assert_eq!(
            interaction.kind().actor_hints(),
            vec![
                (EthAddress::from([1u8; 20]), ActorHint::Eoa),
                (EthAddress::from([7u8; 20]), ActorHint::Contract),
            ]
        );
    }

    #[test]
    fn a_native_transfer_vouches_only_for_its_sender() {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::NativeTransfer(NativeTransfer::try_from(tx(1)).unwrap()),
        );

        assert_eq!(
            interaction.kind().actor_hints(),
            vec![(EthAddress::from([1u8; 20]), ActorHint::Eoa)]
        );
    }

    #[test]
    fn a_deployment_runs_from_the_deployer_to_the_contract() {
        let interaction = Interaction::new(
            EthReceipt::new(true, None, Vec::new()),
            InteractionKind::ContractDeployment {
                contract_address: EthAddress::from([7u8; 20]),
                deployer: EthAddress::from([1u8; 20]),
            },
        );
        let edge = InteractionEdge::new(TxMeta::from(&tx(1)), 0, interaction);
        let (from, to) = edge.endpoints().unwrap();

        assert_eq!(from, &EthAddress::from([1u8; 20]));
        assert_eq!(to, &EthAddress::from([7u8; 20]));
    }
}
