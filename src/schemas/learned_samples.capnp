@0xdf1c2b3a4e5f6789;

# Learned dictionary samples for compression optimization.
# Synced across devices via DHT as a child record of the identity.

struct LearnedSamples {
	schemaVersion @0 :UInt32 = 1;
	chatPatterns @1 :ChatPatterns;
	structuredPatterns @2 :StructuredPatterns;
	lastTraining @3 :UInt64;
}

struct ChatPatterns {
	# Word/n-gram frequency map for training compression dictionaries.
	# Keys are words or n-grams (1-3 words), values are occurrence counts.
	wordFreq @0 :List(FreqEntry);
	
	# Structural templates extracted from messages.
	# e.g., "{sender}:*" for message structure patterns.
	templates @1 :List(Text);
	
	# Emoji frequency map.
	emojiFreq @2 :List(FreqEntry);
	
	# Message type frequency (text, system, stream_chunk, etc.).
	typeFreq @3 :List(FreqEntry);
	
	# Timestamp of last sample collection.
	lastUpdated @4 :UInt64;
}

struct StructuredPatterns {
	# Template frequency for structured records.
	# Values are replaced with wildcards to preserve privacy.
	# e.g., "username\0*\0dob\0*" from "username\0alice\0dob\019900101"
	templateFreq @0 :List(FreqEntry);
	
	# Key pattern frequency (field names that appear in records).
	keyFreq @1 :List(FreqEntry);
	
	# Timestamp of last sample collection.
	lastUpdated @2 :UInt64;
}

struct FreqEntry {
	key @0 :Text;
	count @1 :UInt64;
}
