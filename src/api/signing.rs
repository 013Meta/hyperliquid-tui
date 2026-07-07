//! EIP-712 signing for Hyperliquid exchange actions.
//!
//! Implements the "phantom agent" pattern used by HL for L1 actions:
//! 1. MessagePack-encode the action
//! 2. Append nonce + vault address bytes
//! 3. Keccak-256 hash the result
//! 4. Wrap in an EIP-712 "Agent" typed message
//! 5. Sign with the private key
//!
//! Reference: hyperliquid-python-sdk/hyperliquid/utils/signing.py

use alloy_dyn_abi::eip712::TypedData;
use alloy_primitives::{keccak256, B256};
use alloy_signer::Signer;
use alloy_signer_local::PrivateKeySigner;
use anyhow::{Context, Result};
use serde_json::{json, Value};

use super::types::{ExchangeAction, Signature};

/// L1 domain: used for all exchange actions (orders, cancels, etc.)
fn l1_domain() -> Value {
    json!({
        "name": "Exchange",
        "version": "1",
        "chainId": 1337,
        "verifyingContract": "0x0000000000000000000000000000000000000000"
    })
}

/// Agent types for EIP-712 phantom agent pattern
fn agent_types() -> Value {
    json!({
        "Agent": [
            {"name": "source", "type": "string"},
            {"name": "connectionId", "type": "bytes32"}
        ],
        "EIP712Domain": [
            {"name": "name", "type": "string"},
            {"name": "version", "type": "string"},
            {"name": "chainId", "type": "uint256"},
            {"name": "verifyingContract", "type": "address"}
        ]
    })
}

/// Compute the action hash used in the phantom agent pattern.
///
/// hash = keccak256(msgpack(action) ++ nonce_bytes ++ vault_flag ++ [vault_bytes])
pub fn action_hash(
    action: &ExchangeAction,
    vault_address: Option<&str>,
    nonce: u64,
) -> Result<B256> {
    // MessagePack-encode the action (to_vec_named preserves field names as map keys,
    // matching the SDK's rmp_serde::to_vec_named behavior)
    let packed = rmp_serde::to_vec_named(action)
        .context("failed to msgpack action")?;

    let mut data = packed;

    // Append nonce as 8 big-endian bytes
    data.extend_from_slice(&nonce.to_be_bytes());

    // Append vault address flag + bytes
    match vault_address {
        None => data.push(0x00),
        Some(addr) => {
            data.push(0x01);
            let addr_bytes = parse_address_bytes(addr)?;
            data.extend_from_slice(&addr_bytes);
        }
    }

    Ok(keccak256(&data))
}

/// Sign an exchange action using the phantom agent pattern.
pub async fn sign_l1_action(
    signer: &PrivateKeySigner,
    action: &ExchangeAction,
    vault_address: Option<&str>,
    nonce: u64,
    is_mainnet: bool,
) -> Result<Signature> {
    let hash = action_hash(action, vault_address, nonce)?;

    // Build phantom agent message
    let source = if is_mainnet { "a" } else { "b" };
    let connection_id = format!("0x{}", hex::encode(hash));

    let phantom_agent = json!({
        "source": source,
        "connectionId": connection_id
    });

    let typed_data_json = json!({
        "domain": l1_domain(),
        "types": agent_types(),
        "primaryType": "Agent",
        "message": phantom_agent
    });

    // Parse into alloy's TypedData and sign
    let typed_data: TypedData = serde_json::from_value(typed_data_json)
        .context("failed to parse EIP-712 typed data")?;

    let hash = typed_data.eip712_signing_hash()
        .context("failed to compute EIP-712 signing hash")?;

    let sig = signer
        .sign_hash(&hash)
        .await
        .context("failed to sign")?;

    let v = sig.v() as u8 + 27;
    let r_bytes: [u8; 32] = sig.r().to_be_bytes();
    let s_bytes: [u8; 32] = sig.s().to_be_bytes();

    Ok(Signature {
        r: format!("0x{}", hex::encode(r_bytes)),
        s: format!("0x{}", hex::encode(s_bytes)),
        v,
    })
}

/// Parse a hex address string into 20 bytes.
fn parse_address_bytes(addr: &str) -> Result<[u8; 20]> {
    let stripped = addr.strip_prefix("0x").unwrap_or(addr);
    let bytes = hex::decode(stripped).context("invalid hex address")?;
    if bytes.len() != 20 {
        anyhow::bail!("address must be 20 bytes, got {}", bytes.len());
    }
    let mut arr = [0u8; 20];
    arr.copy_from_slice(&bytes);
    Ok(arr)
}

/// Create a PrivateKeySigner from a hex private key string.
pub fn signer_from_key(private_key: &str) -> Result<PrivateKeySigner> {
    let stripped = private_key.strip_prefix("0x").unwrap_or(private_key);
    stripped
        .parse::<PrivateKeySigner>()
        .context("invalid private key")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{CancelWire, LimitOrderType, LimitTif, OrderTypeWire, OrderWire};

    /// Well-known throwaway test key (also used by hyperliquid-python-sdk tests).
    /// Never fund this address.
    const TEST_KEY: &str = "0x0123456789012345678901234567890123456789012345678901234567890123";
    const NONCE: u64 = 1234567890123;
    const VAULT: &str = "0x1719884eb866cb12b2287399b15f7db5e7d775ea";

    // Expected values below were generated with the official hyperliquid-python-sdk
    // (hyperliquid.utils.signing.action_hash / sign_l1_action) for the identical
    // action, nonce, and key — cross-SDK vectors, not self-referential golden values.

    fn order_action() -> ExchangeAction {
        ExchangeAction::Order {
            orders: vec![OrderWire {
                a: 0,
                b: true,
                p: "29792".into(),
                s: "0.1".into(),
                r: false,
                t: OrderTypeWire::Limit(LimitOrderType {
                    limit: LimitTif { tif: "Gtc".into() },
                }),
                c: None,
            }],
            grouping: "na".into(),
            builder: None,
        }
    }

    fn cancel_action() -> ExchangeAction {
        ExchangeAction::Cancel {
            cancels: vec![CancelWire { a: 0, o: 91490942 }],
        }
    }

    #[test]
    fn action_hash_matches_python_sdk() {
        let hash = action_hash(&order_action(), None, NONCE).unwrap();
        assert_eq!(
            format!("0x{}", hex::encode(hash)),
            "0xa790a7887afc0fab20def868d03fbd78fecf8b63343dac4f9157e169947e715e"
        );
    }

    #[test]
    fn action_hash_with_vault_matches_python_sdk() {
        let hash = action_hash(&order_action(), Some(VAULT), NONCE).unwrap();
        assert_eq!(
            format!("0x{}", hex::encode(hash)),
            "0x99745b5f8bb783fd1d069218d41efa4c5926224a68c99abc91ddf6ea9421b819"
        );
    }

    #[test]
    fn action_hash_is_nonce_sensitive() {
        let h1 = action_hash(&order_action(), None, NONCE).unwrap();
        let h2 = action_hash(&order_action(), None, NONCE + 1).unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn action_hash_rejects_malformed_vault_address() {
        assert!(action_hash(&order_action(), Some("0xdeadbeef"), NONCE).is_err());
        assert!(action_hash(&order_action(), Some("not-an-address"), NONCE).is_err());
    }

    #[tokio::test]
    async fn mainnet_order_signature_matches_python_sdk() {
        let signer = signer_from_key(TEST_KEY).unwrap();
        let sig = sign_l1_action(&signer, &order_action(), None, NONCE, true)
            .await
            .unwrap();
        assert_eq!(sig.r, "0xdf0c9ac6f147c22a98411a9577f83c0f18e485988c12ceb8403fb01a8911277e");
        assert_eq!(sig.s, "0x141519b6ae7b69863817c0dfbb8ca09e92d9a12f2a2db97cf8e0b36b56493141");
        assert_eq!(sig.v, 27);
    }

    #[tokio::test]
    async fn testnet_signature_uses_different_phantom_source() {
        let signer = signer_from_key(TEST_KEY).unwrap();
        let sig = sign_l1_action(&signer, &order_action(), None, NONCE, false)
            .await
            .unwrap();
        // source "b" instead of "a" — must not equal the mainnet signature
        assert_eq!(sig.r, "0x905edb48366290df9e8022dc6d8154b5f1218ed57a4faba4d3930104c95612bb");
        assert_eq!(sig.s, "0x7aacdad0f0a24c746aba82ab20b614b9c06fd2880495b85080ff891064d6cca9");
        assert_eq!(sig.v, 27);
    }

    #[tokio::test]
    async fn cancel_signature_matches_python_sdk() {
        let signer = signer_from_key(TEST_KEY).unwrap();
        let hash = action_hash(&cancel_action(), None, NONCE).unwrap();
        assert_eq!(
            format!("0x{}", hex::encode(hash)),
            "0x6b369b806fbd37e06a58aa3776a2580ed4bdc88a1c99a83a4b757ff998e615d4"
        );
        let sig = sign_l1_action(&signer, &cancel_action(), None, NONCE, true)
            .await
            .unwrap();
        // s is zero-padded to 32 bytes; the python SDK strips the leading zero
        assert_eq!(sig.r, "0x9c931c1ae54124f5145f4317574eb50341c8c8193aeb6b72cacfcac63a0c9f5e");
        assert_eq!(sig.s, "0x0fe9bfcd1bffdec41dd2e9490a38edf1cd327b8cb3b20ccddc677101a9418253");
        assert_eq!(sig.v, 28);
    }

    #[test]
    fn signer_from_key_accepts_prefixed_and_bare_hex() {
        let with_prefix = signer_from_key(TEST_KEY).unwrap();
        let without_prefix = signer_from_key(TEST_KEY.strip_prefix("0x").unwrap()).unwrap();
        assert_eq!(with_prefix.address(), without_prefix.address());
        assert_eq!(
            with_prefix.address().to_string(),
            "0x14791697260E4c9A71f18484C9f997B308e59325"
        );
    }

    #[test]
    fn signer_from_key_rejects_garbage() {
        assert!(signer_from_key("0xnotakey").is_err());
        assert!(signer_from_key("").is_err());
    }
}
