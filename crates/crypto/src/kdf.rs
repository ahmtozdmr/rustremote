//! Argon2id key derivation parameters and master key derivation.

use aes_gcm::aead::{rand_core::RngCore, OsRng};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};
use crate::secret::{MasterKey, SecretString};

/// Length of the random Argon2id salt in bytes.
pub const SALT_LEN: usize = 16;

/// Default memory cost in KiB (64 MiB, per RFC 9106 second recommendation).
pub const DEFAULT_M_COST_KIB: u32 = 65_536;

/// Default iteration count (RFC 9106 second recommendation).
pub const DEFAULT_T_COST: u32 = 3;

/// Default parallelism degree (RFC 9106 second recommendation).
pub const DEFAULT_P_COST: u32 = 4;

/// Non-secret Argon2id parameters stored alongside the database header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Memory cost in KiB.
    pub m_cost_kib: u32,
    /// Number of iterations.
    pub t_cost: u32,
    /// Degree of parallelism.
    pub p_cost: u32,
    /// Random per-vault salt bytes.
    pub salt: [u8; SALT_LEN],
}

impl KdfParams {
    /// Generate default RFC 9106 parameters with a fresh random salt.
    pub fn generate() -> Self {
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        Self {
            m_cost_kib: DEFAULT_M_COST_KIB,
            t_cost: DEFAULT_T_COST,
            p_cost: DEFAULT_P_COST,
            salt,
        }
    }

    /// At most 1 GiB of memory, 20 iterations and 16 lanes.
    pub fn is_acceptable(&self) -> bool {
        self.m_cost_kib <= 1024 * 1024 && self.t_cost <= 20 && self.p_cost <= 16
    }

    /// Construct parameters with explicit cost factors and salt.
    pub fn with_costs(m_cost_kib: u32, t_cost: u32, p_cost: u32, salt: [u8; SALT_LEN]) -> Self {
        Self {
            m_cost_kib,
            t_cost,
            p_cost,
            salt,
        }
    }
}

/// Derive a 256-bit [`MasterKey`] from a master password using Argon2id (v0x13).
///
/// The parameters come from files: more than [`KdfParams::is_acceptable`] is
/// refused, or a file could use up the memory of the computer.
pub fn derive_master_key(password: &SecretString, params: &KdfParams) -> Result<MasterKey> {
    if !params.is_acceptable() {
        return Err(CryptoError::Kdf("the cost parameters are too high".into()));
    }
    let argon_params = Params::new(
        params.m_cost_kib,
        params.t_cost,
        params.p_cost,
        Some(MasterKey::LEN),
    )
    .map_err(|err| CryptoError::Kdf(err.to_string()))?;

    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut output = Zeroizing::new([0u8; MasterKey::LEN]);
    argon2
        .hash_password_into(password.expose().as_bytes(), &params.salt, output.as_mut())
        .map_err(|err| CryptoError::Kdf(err.to_string()))?;

    Ok(MasterKey::from_bytes(*output))
}

#[cfg(test)]
mod tests {
    use super::{derive_master_key, KdfParams};
    use crate::error::CryptoError;
    use crate::secret::SecretString;

    #[test]
    fn costs_a_file_must_not_ask_for_are_refused() {
        for (m, t, p) in [(1024 * 1024 + 1, 1, 1), (1024, 21, 1), (1024, 1, 17)] {
            let params = KdfParams::with_costs(m, t, p, [0; super::SALT_LEN]);
            assert!(derive_master_key(&SecretString::new("pw"), &params).is_err());
        }
    }

    #[test]
    fn derivation_is_deterministic_and_sensitive_to_password_and_salt() {
        let pw1 = SecretString::new("correct horse battery staple");
        let pw2 = SecretString::new("different passphrase");
        let p1 = KdfParams::with_costs(1024, 1, 1, [1; 16]);
        let p2 = KdfParams::with_costs(1024, 1, 1, [2; 16]);

        let k1 = derive_master_key(&pw1, &p1).expect("derive k1");
        let k1_again = derive_master_key(&pw1, &p1).expect("derive k1 again");
        let k_diff_salt = derive_master_key(&pw1, &p2).expect("derive diff salt");
        let k_diff_pw = derive_master_key(&pw2, &p1).expect("derive diff pw");

        assert_eq!(k1.as_bytes(), k1_again.as_bytes());
        assert_ne!(k1.as_bytes(), k_diff_salt.as_bytes());
        assert_ne!(k1.as_bytes(), k_diff_pw.as_bytes());
    }

    #[test]
    fn generate_produces_unique_salts() {
        let a = KdfParams::generate();
        let b = KdfParams::generate();
        assert_ne!(a.salt, b.salt);
    }

    #[test]
    fn invalid_params_return_kdf_error() {
        let pw = SecretString::new("pw");
        let bad = KdfParams::with_costs(1, 1, 1, [0; 16]);
        let err = derive_master_key(&pw, &bad).expect_err("tiny memory cost must fail");
        assert!(matches!(err, CryptoError::Kdf(_)));
    }
}
