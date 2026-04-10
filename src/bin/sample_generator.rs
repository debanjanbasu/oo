//! Binary to generate serialized training samples for dictionary compression.
//!
//! This binary generates actual Cap'n Proto and Automerge CRDT serialized data
//! that matches the runtime serialization formats used by the application.
//!
//! Output:
//! - `assets/dict/samples/structured_capnp.bin` - Cap'n Proto serialized data (chat + structured)

use std::fs;
use std::path::Path;

use anyhow::Result;

#[allow(clippy::all, clippy::pedantic, clippy::nursery)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/mod.rs"));
}

#[path = "../helpers/capnp.rs"]
#[allow(dead_code, unused_macros, unused_imports)]
mod capnp;

use generated::{chat_capnp, totp_capnp, user_capnp};

const CHAT_SCHEMA_VERSION: u32 = 1;
const TOTP_SCHEMA_VERSION: u32 = 1;
const USER_SCHEMA_VERSION: u32 = 1;
const USER_NONCE_LEN: usize = 24;
const USER_SALT_LEN: usize = 32;

fn main() -> Result<()> {
    println!("cargo:rerun-if-changed=src/bin/sample_generator.rs");

    let out_dir = Path::new("assets/dict/samples");
    fs::create_dir_all(out_dir)?;

    generate_structured_samples(out_dir)?;

    println!(
        "Generated serialized training samples in {}",
        out_dir.display()
    );
    Ok(())
}

fn generate_structured_samples(out_dir: &Path) -> Result<()> {
    let mut capnp_samples: Vec<Vec<u8>> = Vec::new();

    let issuers = [
        "Google",
        "GitHub",
        "Amazon",
        "Microsoft",
        "Dropbox",
        "Netflix",
    ];
    let accounts = ["alice@example.com", "bob@test.com", "user@domain.org"];
    let secrets = [
        "JBSWY3DPEHPK3PXP",
        "GEZDGNBVGY3TQOJQ",
        "HXDMVJRCJJYRBNDJ",
        "KVKFKRCPNZQUYMBX",
    ];
    let algorithms = ["SHA1", "SHA256", "SHA512"];
    let digit_counts = [6u32, 8];
    let periods = [30u32, 60];

    for issuer in &issuers {
        for account in &accounts {
            for (secret_idx, secret) in secrets.iter().enumerate() {
                let algorithm = algorithms[secret_idx % algorithms.len()];
                let digits = digit_counts[secret_idx % digit_counts.len()];
                let period = periods[secret_idx % periods.len()];

                let capnp_bytes =
                    serialize_totp_token(issuer, account, secret, algorithm, digits, period)?;
                capnp_samples.push(capnp_bytes);
            }
        }
    }

    let usernames = ["alice", "bob", "charlie", "diana"];
    let dht_keys = [
        "VLD0:abc123:def456:ghi789",
        "VLD0:jkl012:mno345:pqr678",
        "VLD0:stu901:vwx234:yza567",
        "VLD0:bcd890:efg123:hij456",
    ];

    for (i, username) in usernames.iter().enumerate() {
        #[allow(clippy::cast_possible_truncation)]
        #[allow(clippy::cast_possible_wrap)]
        #[allow(clippy::unreadable_literal)]
        let dob = 19_900_101 + i as i32;
        let capnp_bytes = serialize_user_profile(username, dht_keys[i % dht_keys.len()], dob)?;
        capnp_samples.push(capnp_bytes);
    }

    // Chat message samples (merged into unified structured output)
    let chat_usernames = ["alice", "bob", "charlie", "diana", "oo"];
    let messages = [
        "Hey! How's it going?",
        "Pretty good! Just finished lunch",
        "Nice! What did you have?",
        "Homemade pizza, turned out great!",
        "Did you see the meeting invite?",
        "Yeah, 3pm right?",
        "Yep! Conference room B",
        "Got it, thanks!",
        "Also, did you review my PR?",
        "Not yet, I'll check it after the meeting",
        "Movie night still on?",
        "Yes! 7pm at my place",
        "Should I bring snacks?",
        "That would be awesome!",
        "I'll grab some chips and drinks",
        "Perfect! See you then",
    ];

    for batch_start in (0..messages.len()).step_by(5) {
        let batch_end = (batch_start + 5).min(messages.len());
        let batch_messages: Vec<_> = messages[batch_start..batch_end]
            .iter()
            .enumerate()
            .map(|(i, msg)| {
                let sender_idx = (batch_start + i) % chat_usernames.len();
                (chat_usernames[sender_idx], *msg)
            })
            .collect();
        capnp_samples.push(serialize_message_list(&batch_messages)?);
    }

    let capnp_path = out_dir.join("structured_capnp.bin");
    write_length_prefixed(&capnp_path, &capnp_samples)?;

    println!("Generated {} Cap'n Proto samples", capnp_samples.len());
    Ok(())
}

fn serialize_message_list(messages: &[(&str, &str)]) -> Result<Vec<u8>> {
    capnp::pack::<chat_capnp::ChatMessageList>(|mut root| {
        root.schema_version().set(CHAT_SCHEMA_VERSION);
        root.last_updated().set(0);
        #[allow(clippy::cast_possible_truncation)]
        let len = messages.len() as u32;
        let mut list = root.messages().init(len);
        for (i, (sender, content)) in messages.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut message = list.at(idx).get();
            message.id().set_str(&format!("sample-{i}"));
            message.sender_username().set_str(sender);
            message.content().set_str(content);
            #[allow(clippy::cast_possible_truncation)]
            message.timestamp().set(i as u64);
            message.delivery().set(chat_capnp::DeliveryState::Pending);
            message.read_at().set(0);
        }
    })
}

fn serialize_totp_token(
    issuer: &str,
    account: &str,
    secret: &str,
    algorithm: &str,
    digits: u32,
    period: u32,
) -> Result<Vec<u8>> {
    capnp::pack::<totp_capnp::TotpTokenList>(|mut root| {
        root.schema_version().set(TOTP_SCHEMA_VERSION);
        root.last_updated().set(0);
        let mut tokens = root.tokens().init(1);
        let mut token = tokens.at(0).get();
        token.issuer().set_str(issuer);
        token.account_name().set_str(account);
        token.secret().set_str(secret);
        token.algorithm().set_str(algorithm);
        token.digits().set(digits);
        token.period().set(period);
        token.created_at().set(0);
        token.updated_at().set(0);
    })
}

fn sample_account_id(username: &str) -> String {
    let mut raw = [0u8; 16];
    for (i, b) in username.as_bytes().iter().enumerate() {
        let idx = i % raw.len();
        let step = i.to_le_bytes()[0].wrapping_mul(17);
        raw[idx] = raw[idx].wrapping_add(*b).wrapping_add(step);
    }
    let mut out = String::with_capacity(32);
    for b in raw {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn sample_user_salt(username: &str) -> [u8; USER_SALT_LEN] {
    let mut salt = [0u8; USER_SALT_LEN];
    for (i, b) in username.as_bytes().iter().enumerate() {
        let idx = i % USER_SALT_LEN;
        let step = i.to_le_bytes()[0].wrapping_mul(29);
        salt[idx] = salt[idx].wrapping_add(*b).wrapping_add(step);
    }
    salt
}

fn sample_user_nonce(username: &str) -> [u8; USER_NONCE_LEN] {
    let mut nonce = [0u8; USER_NONCE_LEN];
    for (i, b) in username.as_bytes().iter().enumerate() {
        let idx = i % USER_NONCE_LEN;
        nonce[idx] = nonce[idx].wrapping_add(*b).wrapping_add(i.to_le_bytes()[0]);
    }
    nonce
}

fn serialize_user_profile(username: &str, dht_key: &str, dob: i32) -> Result<Vec<u8>> {
    let nonce = sample_user_nonce(username);
    let salt = sample_user_salt(username);
    let ciphertext = format!("encrypted-keypair:{username}");

    capnp::pack::<user_capnp::User>(|mut root| {
        root.schema_version().set(USER_SCHEMA_VERSION);
        root.username().set_str(username);
        let mut key_pair = root.key_pair().init();
        key_pair.ciphertext().set_slice(ciphertext.as_bytes());
        key_pair.nonce().set_slice(&nonce);
        root.dht_key().set_str(dht_key);
        root.dob().set(dob);
        root.pin_hash().set_str("");
        root.terms_accepted().set(true);
        root.biometrics_enabled().set(false);
        root.account_id().set_str(&sample_account_id(username));
        root.salt().set_slice(&salt);
    })
}

fn write_length_prefixed(path: &Path, samples: &[Vec<u8>]) -> Result<()> {
    let mut buf = Vec::new();
    for sample in samples {
        #[allow(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(sample.len() as u32).to_le_bytes());
        buf.extend_from_slice(sample);
    }
    fs::write(path, &buf)?;
    Ok(())
}
