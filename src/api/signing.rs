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
