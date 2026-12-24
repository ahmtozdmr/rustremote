//! Files that open only with a code made by the program: invitations and spare
//! keys. The key comes from the code with Argon2id, the content is sealed with
//! AES-256-GCM, and what stands before it (the kind of the file and the costs)
//! is authenticated with it.

use rustremote_crypto::{decrypt, derive_master_key, encrypt, KdfParams, MasterKey, SecretString};
use serde::de::DeserializeOwned;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::error::{Result, TeamError};

const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Largest file that is read.
pub const MAX_FILE: usize = 1024 * 1024;

/// A code of `chars` random characters (5 bits each, at most 32 of them) as it
/// is shown: `ABCD-EFGH-JKMN`.
pub(crate) fn new_code(chars: usize) -> SecretString {
    let random = MasterKey::generate();
    let mut code = String::new();
    for (i, byte) in random.as_bytes().iter().take(chars).enumerate() {
        if i > 0 && i % 4 == 0 {
            code.push('-');
        }
        code.push(char::from(CODE_ALPHABET[usize::from(byte & 0x1f)]));
    }
    SecretString::new(code)
}

/// The code without what people change when they type it.
fn typed(code: &SecretString) -> SecretString {
    let text = code.expose().chars().filter(char::is_ascii_alphanumeric);
    let text = text.map(|c| match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    });
    SecretString::new(text.collect::<String>())
}

/// Encrypt `content`; `code` is needed to open it. `magic` says what kind of
/// file it is.
pub(crate) fn seal<T: Serialize>(
    magic: &[u8; 8],
    content: &T,
    code: &SecretString,
    params: &KdfParams,
) -> Result<Vec<u8>> {
    let key = derive_master_key(&typed(code), params)?;
    let head = serde_json::to_vec(params)?;
    let mut file = magic.to_vec();
    file.extend_from_slice(&(head.len() as u32).to_le_bytes());
    file.extend_from_slice(&head);
    let content = Zeroizing::new(serde_json::to_vec(content)?);
    let blob = encrypt(&key, &content, &file)?;
    file.extend_from_slice(&blob);
    Ok(file)
}

/// Open a file of the kind `magic` with its code.
pub(crate) fn open<T: DeserializeOwned>(
    magic: &[u8; 8],
    file: &[u8],
    code: &SecretString,
) -> Result<T> {
    let start = magic.len() + 4;
    if file.len() > MAX_FILE || file.len() < start || !file.starts_with(magic) {
        return Err(TeamError::NotAFile);
    }
    let len = file[magic.len()..start]
        .iter()
        .rev()
        .fold(0usize, |sum, byte| sum << 8 | usize::from(*byte));
    let end = start.saturating_add(len);
    if len > 4096 || end > file.len() {
        return Err(TeamError::NotAFile);
    }
    let params: KdfParams =
        serde_json::from_slice(&file[start..end]).map_err(|_| TeamError::NotAFile)?;
    // A file must not be able to use up the memory of the computer.
    if params.m_cost_kib > 1024 * 1024 || params.t_cost > 20 || params.p_cost > 16 {
        return Err(TeamError::NotAFile);
    }
    let key = derive_master_key(&typed(code), &params)?;
    let content = decrypt(&key, &file[end..], &file[..end]).map_err(|_| TeamError::WrongCode)?;
    Ok(serde_json::from_slice(&content)?)
}
