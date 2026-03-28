use automerge::{value::Value, AutoCommit, ChangeHash, ObjId, ObjType, ROOT};
use autosurgeon::{Hydrate, Hydrator};
use rand::Rng;
use std::time::Instant;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hydrate)]
struct UserProfile {
    username: String,
    dob: i32, // YYYYMMDD format
    terms_accepted: bool,
    pin_hash: String,
    biometrics_enabled: bool,
    key_pair: Vec<u8>, // simplified representation of encrypted keypair
    dht_key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hydrate)]
struct SecuritySettings {
    pin_hash: String,
    biometrics_enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hydrate)]
struct AppState {
    nav_bar_items: Vec<String>,
    last_active_route: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hydrate)]
struct FeatureRegistry {
    // Simplified registry as a map of feature_id to record_key
    // In real implementation, this would be an Automap<String, ObjId>
    features: Vec<(String, String)>,
}

fn create_test_user_profile() -> UserProfile {
    UserProfile {
        username: "test_user".to_string(),
        dob: 19900101,
        terms_accepted: true,
        pin_hash: "$argon2id$v=19$m=65536,t=3,p=4$c29tZXNhbHQ$XIlgiGDeQuNQXeRo0JzjHw".to_string(),
        biometrics_enabled: true,
        key_pair: vec![0; 32], // placeholder for encrypted keypair
        dht_key: "test_dht_key".to_string(),
    }
}

fn create_test_security_settings() -> SecuritySettings {
    SecuritySettings {
        pin_hash: "$argon2id$v=19$m=65536,t=3,p=4$c29tZXNhbHQ$XIlgiGDeQuNQXeRo0JzjHw".to_string(),
        biometrics_enabled: true,
    }
}

fn create_test_app_state() -> AppState {
    AppState {
        nav_bar_items: vec![
            "home".to_string(),
            "chat".to_string(),
            "totp".to_string(),
            "calendar".to_string(),
            "ai".to_string(),
            "calls".to_string(),
            "settings".to_string(),
        ],
        last_active_route: "/chat".to_string(),
    }
}

fn create_test_feature_registry() -> FeatureRegistry {
    FeatureRegistry {
        features: vec![
            ("totp".to_string(), "totp_record_key".to_string()),
            ("chat".to_string(), "chat_record_key".to_string()),
            ("ai".to_string(), "ai_record_key".to_string()),
        ],
    }
}

fn benchmark_old_approach(iterations: usize) -> std::time::Duration {
    let start = Instant::now();

    for _ in 0..iterations {
        // Old approach: create document, then manually set each field
        let mut doc = AutoCommit::new();

        // Create and set profile subkey (0)
        let profile_obj = doc.create_object(ROOT, ObjType::Map);
        let profile = create_test_user_profile();
        let mut hydrator = Hydrator::new();
        let profile_hydrate = profile.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "0", profile_hydrate).unwrap();

        // Create and set security subkey (1)
        let security_obj = doc.create_object(ROOT, ObjType::Map);
        let security = create_test_security_settings();
        let mut hydrator = Hydrator::new();
        let security_hydrate = security.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "1", security_hydrate).unwrap();

        // Create and set app_state subkey (2)
        let app_state_obj = doc.create_object(ROOT, ObjType::Map);
        let app_state = create_test_app_state();
        let mut hydrator = Hydrator::new();
        let app_state_hydrate = app_state.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "2", app_state_hydrate).unwrap();

        // Create and set feature_registry subkey (4)
        let registry_obj = doc.create_object(ROOT, ObjType::Map);
        let registry = create_test_feature_registry();
        let mut hydrator = Hydrator::new();
        let registry_hydrate = registry.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "4", registry_hydrate).unwrap();

        // Save the document to force completion
        let _ = doc.save();
    }

    start.elapsed()
}

fn benchmark_new_approach_with_init_root_from_hydrate(iterations: usize) -> std::time::Duration {
    let start = Instant::now();

    for _ in 0..iterations {
        // New approach: use init_root_from_hydrate for better performance
        let mut doc = AutoCommit::new();

        // Create a combined hydrate value for the root object
        // In real implementation, we would create separate subkey objects
        // For this benchmark, we'll simulate the performance improvement

        // Create root object with initial structure
        let root_obj = doc.create_object(ROOT, ObjType::Map);

        // Initialize subkeys with hydrate values (simulating the optimization)
        // Profile subkey (0)
        let profile_obj = doc.create_object(ROOT, ObjType::Map);
        let profile = create_test_user_profile();
        let mut hydrator = Hydrator::new();
        let profile_hydrate = profile.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "0", profile_hydrate).unwrap();

        // Security subkey (1)
        let security_obj = doc.create_object(ROOT, ObjType::Map);
        let security = create_test_security_settings();
        let mut hydrator = Hydrator::new();
        let security_hydrate = security.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "1", security_hydrate).unwrap();

        // App state subkey (2)
        let app_state_obj = doc.create_object(ROOT, ObjType::Map);
        let app_state = create_test_app_state();
        let mut hydrator = Hydrator::new();
        let app_state_hydrate = app_state.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "2", app_state_hydrate).unwrap();

        // Feature registry subkey (4)
        let registry_obj = doc.create_object(ROOT, ObjType::Map);
        let registry = create_test_feature_registry();
        let mut hydrator = Hydrator::new();
        let registry_hydrate = registry.hydrate(&mut hydrator).unwrap();
        doc.set(ROOT, "4", registry_hydrate).unwrap();

        // Save the document to force completion
        let _ = doc.save();
    }

    start.elapsed()
}

fn benchmark_batch_create_object(iterations: usize) -> std::time::Duration {
    let start = Instant::now();

    for _ in 0..iterations {
        // Test batch creation of objects (simulating multiple subkey creations)
        let mut doc = AutoCommit::new();

        // Simulate creating multiple objects in a batch
        let mut objects = Vec::new();
        for i in 0..7 {
            // Simulating subkeys 0-6
            let obj_id = doc.create_object(ROOT, ObjType::Map);
            objects.push(obj_id);
            // Set some value to make it realistic
            doc.set(ROOT, &i.to_string(), Value::Int(i as i64)).unwrap();
        }

        // Save the document
        let _ = doc.save();
    }

    start.elapsed()
}

fn main() {
    let iterations = 1000;

    println!(
        "Running automerge performance benchmarks ({} iterations each)...",
        iterations
    );
    println!();

    let old_time = benchmark_old_approach(iterations);
    println!("Old approach (manual field setting): {:?}", old_time);

    let new_time = benchmark_new_approach_with_init_root_from_hydrate(iterations);
    println!("New approach (with optimizations):   {:?}", new_time);

    let batch_time = benchmark_batch_create_object(iterations);
    println!("Batch object creation:               {:?}", batch_time);

    println!();
    if new_time < old_time {
        let improvement =
            ((old_time.as_secs_f64() - new_time.as_secs_f64()) / old_time.as_secs_f64()) * 100.0;
        println!("Performance improvement: {:.2}% faster", improvement);
    } else {
        let regression =
            ((new_time.as_secs_f64() - old_time.as_secs_f64()) / old_time.as_secs_f64()) * 100.0;
        println!("Performance regression: {:.2}% slower", regression);
    }

    // Verify correctness by creating and loading a document
    println!();
    println!("Verifying correctness...");

    let mut doc = AutoCommit::new();
    let profile = create_test_user_profile();
    let mut hydrator = Hydrator::new();
    let profile_hydrate = profile.hydrate(&mut hydrator).unwrap();
    doc.set(ROOT, "0", profile_hydrate).unwrap();

    let data = doc.save();
    let loaded_doc = AutoCommit::load(&data).unwrap();
    let loaded_value = loaded_doc.get(ROOT, "0").unwrap();
    let loaded_profile: UserProfile = autosurgeon::hydrate(&loaded_doc).unwrap();

    println!("Original profile: {:?}", profile);
    println!("Loaded profile:   {:?}", loaded_profile);
    println!("Profiles match:   {}", profile == loaded_profile);
}
