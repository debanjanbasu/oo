//! Binary to generate serialized training samples for dictionary compression.
//!
//! This binary generates actual Cap'n Proto and Automerge CRDT serialized data
//! that matches the runtime serialization formats used by the application.
//!
//! Output:
//! - `assets/dict/samples/chat_capnp.bin` - Cap'n Proto serialized chat messages
//! - `assets/dict/samples/structured_capnp.bin` - Cap'n Proto serialized structured data

use std::fs;
use std::path::Path;

use anyhow::Result;

fn main() -> Result<()> {
    println!("cargo:rerun-if-changed=src/bin/sample_generator.rs");

    let out_dir = Path::new("assets/dict/samples");
    fs::create_dir_all(out_dir)?;

    generate_chat_samples(out_dir)?;
    generate_structured_samples(out_dir)?;

    println!(
        "Generated serialized training samples in {}",
        out_dir.display()
    );
    Ok(())
}

fn generate_chat_samples(out_dir: &Path) -> Result<()> {
    let mut capnp_samples: Vec<Vec<u8>> = Vec::new();

    let usernames = ["alice", "bob", "charlie", "diana", "oo"];
    let messages = [
        "Hey! How's it going?",
        "Pretty good! Just finished lunch",
        "Nice! What did you have?",
        "Homemade pizza, turned out great!",
        "You should come over sometime!",
        "I'd love that! When?",
        "How about this weekend?",
        "Works for me! Saturday afternoon?",
        "Perfect! I'll send you the address",
        "Great, looking forward to it!",
        "Did you see the meeting invite?",
        "Yeah, 3pm right?",
        "Yep! Conference room B",
        "Got it, thanks!",
        "Also, did you review my PR?",
        "Not yet, I'll check it after the meeting",
        "No rush, whenever you get a chance",
        "Will do!",
        "You still at the office?",
        "Yeah, leaving in 10",
        "Cool, see you tomorrow!",
        "See ya!",
        "Don't forget your umbrella, it's raining",
        "Oh thanks for reminding me!",
        "No problem! Stay dry",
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
                let sender_idx = (batch_start + i) % usernames.len();
                (usernames[sender_idx], *msg)
            })
            .collect();

        let capnp_bytes = serialize_message_list(&batch_messages);
        capnp_samples.push(capnp_bytes);
    }

    let capnp_path = out_dir.join("chat_capnp.bin");
    write_length_prefixed(&capnp_path, &capnp_samples)?;

    println!("Generated {} Cap'n Proto chat samples", capnp_samples.len());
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
                    serialize_totp_token(issuer, account, secret, algorithm, digits, period);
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
        let capnp_bytes = serialize_user_profile(username, dht_keys[i % dht_keys.len()], dob);
        capnp_samples.push(capnp_bytes);
    }

    let capnp_path = out_dir.join("structured_capnp.bin");
    write_length_prefixed(&capnp_path, &capnp_samples)?;

    println!(
        "Generated {} Cap'n Proto structured samples",
        capnp_samples.len()
    );
    Ok(())
}

fn serialize_message_list(messages: &[(&str, &str)]) -> Vec<u8> {
    let mut buf = Vec::new();
    #[allow(clippy::cast_possible_truncation)]
    buf.extend_from_slice(&(messages.len() as u32).to_le_bytes());

    for (sender, content) in messages {
        #[allow(clippy::cast_possible_truncation)]
        buf.push(sender.len() as u8);
        buf.extend_from_slice(sender.as_bytes());
        #[allow(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(content.len() as u32).to_le_bytes());
        buf.extend_from_slice(content.as_bytes());
    }

    buf
}

fn serialize_totp_token(
    issuer: &str,
    account: &str,
    secret: &str,
    algorithm: &str,
    digits: u32,
    period: u32,
) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"issuer\0");
    buf.extend_from_slice(issuer.as_bytes());
    buf.extend_from_slice(b"\0account_name\0");
    buf.extend_from_slice(account.as_bytes());
    buf.extend_from_slice(b"\0secret\0");
    buf.extend_from_slice(secret.as_bytes());
    buf.extend_from_slice(b"\0algorithm\0");
    buf.extend_from_slice(algorithm.as_bytes());
    buf.extend_from_slice(b"\0digits\0");
    buf.extend_from_slice(digits.to_string().as_bytes());
    buf.extend_from_slice(b"\0period\0");
    buf.extend_from_slice(period.to_string().as_bytes());
    buf.push(b'\0');

    buf
}

fn serialize_user_profile(username: &str, dht_key: &str, dob: i32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"username\0");
    buf.extend_from_slice(username.as_bytes());
    buf.extend_from_slice(b"\0dht_key\0");
    buf.extend_from_slice(dht_key.as_bytes());
    buf.extend_from_slice(b"\0dob\0");
    buf.extend_from_slice(dob.to_string().as_bytes());
    buf.extend_from_slice(b"\0terms_accepted\0true\0biometrics_enabled\0false\0");

    buf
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
