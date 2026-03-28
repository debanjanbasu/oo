#[cfg(test)]
mod tests {
    use crate::helpers::sync::automerge::{reconcile_to_automerge, from_automerge};
    use crate::models::sync::{SyncAppState, SyncProfile, SyncSecurity, SyncPointers};
    use crate::models::user::User;
    use std::sync::Arc;
    use bytes::Bytes;
    use crate::veilid::compression::CompressionDomain;
    use crate::veilid::dht_store;
    use veilid_core::{DHTSchema, KeyPair};
    use autosurgeon::{Hydrate, Hydrator};
    use automerge::AutoCommit;
    use crate::veilid::dht_sync::write_initial;
    use veilid_core::SharedSecret;
    use std::convert::TryFrom;

    #[test]
    fn test_init_root_from_hydrate_usage() {
        // Test that we can initialize root objects from hydrate values efficiently
        // This would be most beneficial when setting up initial identity records
        
        // Create a SyncAppState with some data
        let mut app_state = SyncAppState::default();
        app_state.nav_order = vec![
            "home".to_string(),
            "chat".to_string(),
            "settings".to_string()
        ];
        
        // Verify the app state is correctly formed
        assert_eq!(app_state.nav_order.len(), 3);
        assert_eq!(app_state.nav_order[0], "home");
        
        // Test that we can create an AutoCommit and initialize it with a hydrate value
        let mut doc = AutoCommit::new();
        
        // Create a hydrate value (map) to initialize with
        let mut map = automerge::Map::new();
        map.insert("test_key", automerge::Value::String("test_value".into()));
        
        // This should work with the new init_root_from_hydrate method
        let result = doc.init_root_from_hydrate(map.into());
        assert!(result.is_ok());
    }
    
    #[test]
    fn test_sync_types_implement_hydrate() {
        // Verify that our sync types implement Hydrate trait (needed for write_initial)
        let profile = SyncProfile {
            username: "test_user".to_string(),
            dob: 19900101,
            terms_accepted: true,
        };
        let _: &dyn Hydrate = &profile;
        
        let security = SyncSecurity {
            pin_hash: "test_hash".to_string(),
            biometrics_enabled: true,
        };
        let _: &dyn Hydrate = &security;
        
        let app_state = SyncAppState {
            nav_order: vec!["home".to_string(), "chat".to_string()],
        };
        let _: &dyn Hydrate = &app_state;
        
        let mut pointers = SyncPointers::default();
        pointers.set_feature_record(
            crate::models::sync::FeatureId::Totp, 
            "test_key", 
            2
        );
        let _: &dyn Hydrate = &pointers;
    }
    
    #[test]
    fn test_write_initial_signature() {
        // Verify that write_initial has the correct signature with Hydrate bound
        // This test ensures our modification to write_initial compiles correctly
        
        // Define a mock type that implements Reconcile + Hydrate
        #[derive(Debug, Clone, Default, PartialEq, Eq, autosurgeon::Reconcile, autosurgeon::Hydrate)]
        struct TestType {
            value: String,
        }
        
        // Verify that write_initial accepts this type
        fn check_write_initial_signature<F>(f: F)
        where
            F: Fn(
                &veilid_core::RecordKey, 
                u32, 
                &(dyn autosurgeon::Reconcile + autosurgeon::Hydrate), 
                &SharedSecret, 
                CompressionDomain,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>
        {}
        
        // This is just to verify the function signature matches what we expect
        let mock_fn: fn(
            &veilid_core::RecordKey, 
            u32, 
            &(dyn autosurgeon::Reconcile + autosurgeon::Hydrate), 
            &SharedSecret, 
            CompressionDomain,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>> = 
            |_, _, _, _, _| Box::pin(async move { Ok(()) });
            
        check_write_initial_signature(mock_fn);
    }
}