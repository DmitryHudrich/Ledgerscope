use std::{collections::HashMap, sync::LazyLock};

use alloy_primitives::keccak256;

const SIGNATURES: &[&str] = &[
    "transfer(address,uint256)",
    "transferFrom(address,address,uint256)",
    "approve(address,uint256)",
    "increaseAllowance(address,uint256)",
    "decreaseAllowance(address,uint256)",
    "increaseApproval(address,uint256)",
    "decreaseApproval(address,uint256)",
    "permit(address,address,uint256,uint256,uint8,bytes32,bytes32)",
    "setApprovalForAll(address,bool)",
    "safeTransferFrom(address,address,uint256)",
    "safeTransferFrom(address,address,uint256,bytes)",
    "safeTransferFrom(address,address,uint256,uint256,bytes)",
    "deposit()",
    "deposit(uint256)",
    "deposit(uint256,address)",
    "withdraw()",
    "withdraw(uint256)",
    "withdraw(uint256,address,address)",
    "stake()",
    "stake(uint256)",
    "unstake(uint256)",
    "claim()",
    "claim(address)",
    "claimRewards()",
    "getReward()",
    "exit()",
    "mint(uint256)",
    "mint(address,uint256)",
    "burn(uint256)",
    "redeem(uint256)",
    "borrow(uint256)",
    "repayBorrow(uint256)",
    "supply(address,uint256,address,uint16)",
    "multicall(bytes[])",
    "multicall(uint256,bytes[])",
    "execute(bytes,bytes[])",
    "execute(bytes,bytes[],uint256)",
    "swapExactTokensForTokens(uint256,uint256,address[],address,uint256)",
    "swapExactTokensForETH(uint256,uint256,address[],address,uint256)",
    "swapExactETHForTokens(uint256,address[],address,uint256)",
    "swapTokensForExactTokens(uint256,uint256,address[],address,uint256)",
    "addLiquidity(address,address,uint256,uint256,uint256,uint256,address,uint256)",
    "addLiquidityETH(address,uint256,uint256,uint256,address,uint256)",
    "removeLiquidity(address,address,uint256,uint256,uint256,address,uint256)",
    "removeLiquidityETH(address,uint256,uint256,uint256,address,uint256)",
    "transferOwnership(address)",
    "renounceOwnership()",
    "execTransaction(address,uint256,bytes,uint8,uint256,uint256,uint256,address,address,bytes)",
    "submitTransaction(address,uint256,bytes)",
    "confirmTransaction(uint256)",
    "executeTransaction(uint256)",
    "multiSend(bytes)",
];

const TOKEN_METHODS: &[&str] = &[
    "transfer",
    "transferFrom",
    "approve",
    "increaseAllowance",
    "decreaseAllowance",
    "increaseApproval",
    "decreaseApproval",
    "permit",
];

static NAMES: LazyLock<HashMap<[u8; 4], &'static str>> = LazyLock::new(|| {
    SIGNATURES
        .iter()
        .filter_map(|signature| {
            let hash = keccak256(signature.as_bytes());
            let selector = [hash[0], hash[1], hash[2], hash[3]];
            let (name, _) = signature.split_once('(')?;
            Some((selector, name))
        })
        .collect()
});

pub fn selector_of(data: &[u8]) -> Option<[u8; 4]> {
    data.first_chunk::<4>().copied()
}

pub fn method_name(selector: &[u8; 4]) -> Option<&'static str> {
    NAMES.get(selector).copied()
}

pub fn is_token_method(selector: &[u8; 4]) -> bool {
    method_name(selector).is_some_and(|name| TOKEN_METHODS.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_known_selectors_have_names() {
        assert_eq!(method_name(&[0xa9, 0x05, 0x9c, 0xbb]), Some("transfer"));
        assert_eq!(method_name(&[0x09, 0x5e, 0xa7, 0xb3]), Some("approve"));
        assert_eq!(method_name(&[0xd0, 0xe3, 0x0d, 0xb0]), Some("deposit"));
        assert_eq!(method_name(&[0, 0, 0, 0]), None);
    }

    #[test]
    fn short_data_has_no_selector() {
        assert_eq!(selector_of(&[1, 2, 3]), None);
    }
}
