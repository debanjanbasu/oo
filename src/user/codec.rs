use std::sync::Arc;

use anyhow::Result;
use bytes::Bytes;

use crate::{
    helpers::capnp::{pack, unpack},
    models::generated::user_capnp::User as UserCapnp,
};

use super::{
    EncryptedKeypair, NONCE_LEN, USER_SCHEMA_VERSION, User, UserIdentity, UserProfile, UserRuntime,
    UserSecurity,
};

pub(super) fn pack_user(user: &User) -> Result<Vec<u8>> {
    pack::<UserCapnp>(|mut root| {
        root.schema_version().set(USER_SCHEMA_VERSION);
        root.username().set_str(&user.identity.username);
        let mut key_pair = root.key_pair().init();
        key_pair
            .ciphertext()
            .set_slice(&user.encrypted_keypair.ciphertext);
        key_pair.nonce().set_slice(&user.encrypted_keypair.nonce);
        root.dht_key().set_str(&user.identity.dht_key);
        root.dob().set(user.profile.dob);
        root.pin_hash().set_str(&user.security.pin_hash);
        root.terms_accepted().set(user.profile.terms_accepted);
        root.biometrics_enabled()
            .set(user.security.biometrics_enabled);
        root.account_id().set_str(&user.identity.account_id);
        root.salt().set_slice(&user.identity.salt);
    })
}

pub(super) fn unpack_user(bytes: &[u8]) -> Result<(User, u32)> {
    unpack::<UserCapnp, _>(bytes, |root| {
        let key_pair = root.key_pair().get();
        let nonce_slice = key_pair.nonce().get().as_slice();
        if nonce_slice.len() != NONCE_LEN {
            anyhow::bail!("nonce length mismatch");
        }
        let account_id = root.account_id().get().as_str()?;
        if account_id.is_empty() {
            anyhow::bail!("account_id missing");
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(nonce_slice);
        Ok((
            User {
                identity: UserIdentity {
                    username: root.username().get().as_str()?.into(),
                    dht_key: Arc::from(root.dht_key().get().as_str()?),
                    account_id: Arc::from(account_id),
                    salt: root.salt().get().as_slice().to_vec(),
                },
                encrypted_keypair: EncryptedKeypair {
                    ciphertext: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                    nonce,
                },
                profile: UserProfile {
                    dob: root.dob(),
                    terms_accepted: root.terms_accepted(),
                },
                security: UserSecurity {
                    pin_hash: root.pin_hash().get().as_str()?.to_string(),
                    biometrics_enabled: root.biometrics_enabled(),
                },
                runtime: UserRuntime::default(),
            },
            root.schema_version(),
        ))
    })
}
