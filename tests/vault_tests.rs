use rusty_vault::generator::{generate_password, GeneratorConfig};
use rusty_vault::{
    broker::AgentGrantRequest,
    vault::{ApiKeyDetails, Vault, VaultEntry},
};

#[test]
fn test_vault_crud_lifecycle() {
    let mut vault = Vault::new();
    let entry = VaultEntry::new(
        "GitHub",
        "pranav256",
        "pranav@example.com",
        "SecretPass123!",
    );
    vault.add_entry(entry.clone());
    assert_eq!(vault.entries.len(), 1);

    let search_results = vault.search("github");
    assert_eq!(search_results.len(), 1);
    assert_eq!(search_results[0].username, "pranav256");

    let deleted = vault.remove_entry(&entry.id);
    assert!(deleted);
    assert_eq!(vault.entries.len(), 0);
}

#[test]
fn test_password_generator_constraints() {
    let config = GeneratorConfig {
        length: 24,
        uppercase: true,
        lowercase: true,
        numbers: true,
        symbols: true,
        exclude_ambiguous: true,
    };
    let password = generate_password(&config);
    assert_eq!(password.len(), 24);
}
#[test]
fn encrypted_roundtrip_history_and_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let mut v = Vault::new();
    let key = rusty_vault::crypto::derive_key("long test master passphrase", &v.salt).unwrap();
    let mut e = VaultEntry::new("GitHub", "alex", "", "original-password");
    e.tags = vec!["Development".into()];
    e.favorite = true;
    e.totp_secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    e.fields = vec![("Recovery".into(), "old-recovery-code".into())];
    e.attachments.push(rusty_vault::vault::Attachment {
        name: "codes.txt".into(),
        bytes: b"recovery-secret".to_vec(),
    });
    v.add_entry(e.clone());
    v.settings.browser_enabled = true;
    v.settings.agent_use_enabled = true;
    let mut api_key = VaultEntry::new("Synthetic API", "", "", "canary-secret");
    api_key.kind = "API key".into();
    let api_key_id = api_key.id.clone();
    v.add_entry(api_key);
    let (client, token) = v.enroll_agent_client("Synthetic agent").unwrap();
    let authenticated = v.authenticate_agent_client(&token).unwrap();
    let grant = v
        .create_agent_grant(AgentGrantRequest {
            client: authenticated,
            credential_id: api_key_id,
            destination: "https://api.example.com".into(),
            repository: "synthetic/widgets".into(),
            actions: vec!["widgets.read".into()],
            expires_at: None,
            max_uses: Some(3),
        })
        .unwrap();
    v.save_to_file(&path, &key).unwrap();
    let original = std::fs::read(&path).unwrap();
    e.password = "updated-password".into();
    e.fields[0].1 = "new-recovery-code".into();
    v.update_entry(e.clone());
    v.entries[0].deleted_at = Some(chrono::Utc::now());
    v.save_to_file(&path, &key).unwrap();
    assert_eq!(
        std::fs::read(path.with_extension("enc.bak")).unwrap(),
        original
    );
    let (loaded, _) = Vault::load_from_file(&path, "long test master passphrase").unwrap();
    assert_eq!(loaded.entries[0].history[0].password, "original-password");
    assert_eq!(
        loaded.entries[0].totp_secret,
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
    );
    assert_eq!(
        loaded.entries[0].history[0].totp_secret,
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
    );
    assert_eq!(
        loaded.entries[0].history[0].fields[0].1,
        "old-recovery-code"
    );
    assert_eq!(loaded.entries[0].attachments[0].bytes, b"recovery-secret");
    assert!(loaded.settings.browser_enabled);
    assert!(loaded.settings.agent_use_enabled);
    assert_eq!(loaded.agent_grants, vec![grant]);
    assert_eq!(loaded.agent_clients, vec![client]);
    assert!(loaded.entries[0].deleted_at.is_some());
    assert_eq!(loaded.search("Development").len(), 1);
    assert!(!String::from_utf8(std::fs::read(&path).unwrap())
        .unwrap()
        .contains("updated-password"));
    assert!(Vault::load_from_file(&path, "wrong password").is_err());
}

#[test]
fn reads_original_version_one_vault() {
    use rusty_vault::crypto;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.enc");
    let salt = crypto::generate_salt();
    let key = crypto::derive_key("old-password", &salt).unwrap();
    let e = VaultEntry::new("Original", "user", "", "pass");
    let mut entry = serde_json::to_value(&e).unwrap();
    for field in [
        "favorite",
        "tags",
        "kind",
        "api_key",
        "totp_secret",
        "expires_at",
        "deleted_at",
        "history",
        "fields",
        "attachments",
    ] {
        entry.as_object_mut().unwrap().remove(field);
    }
    let data = serde_json::json!({"version":1,"entries":[entry]});
    let mut encrypted = crypto::encrypt(&key, &serde_json::to_vec(&data).unwrap()).unwrap();
    encrypted.salt = salt.to_vec();
    std::fs::write(&path, serde_json::to_vec(&encrypted).unwrap()).unwrap();
    let (v, _) = Vault::load_from_file(&path, "old-password").unwrap();
    assert_eq!(v.entries[0].service, "Original");
    assert!(!v.entries[0].favorite);
    assert_eq!(v.settings.clipboard_seconds, 30);
    assert!(!v.settings.browser_enabled);
}

#[test]
fn failed_backup_does_not_replace_vault() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let mut v = Vault::new();
    let key = rusty_vault::crypto::derive_key("test-password", &v.salt).unwrap();
    v.save_to_file(&path, &key).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::create_dir(path.with_extension("enc.bak")).unwrap();
    v.add_entry(VaultEntry::new("New", "", "", "secret"));
    assert!(v.save_to_file(&path, &key).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn csv_quoted_values_and_unknown_columns_are_preserved() {
    use rusty_vault::vault::{read_csv, write_csv};
    let csv=b"title,username,password,notes,extra\n\"Example, Inc\",alex,\"quote\"\"pass\",\"line one\nline two\",custom-value\n";
    let entries = read_csv(csv).unwrap();
    assert_eq!(entries[0].service, "Example, Inc");
    assert_eq!(entries[0].password, "quote\"pass");
    assert_eq!(entries[0].notes, "line one\nline two");
    assert_eq!(entries[0].fields[0].1, "custom-value");
    let again = read_csv(&write_csv(&entries).unwrap()).unwrap();
    assert_eq!(again[0].password, entries[0].password);
    assert_eq!(
        String::from_utf8(write_csv(&entries).unwrap())
            .unwrap()
            .lines()
            .next(),
        Some("title,username,email,password,url,notes,group,tags,type,provider,account,api_origin,source_url,expires_at")
    );
    let older = read_csv(b"title,totp\nExample,legacy-secret\n").unwrap();
    assert_eq!(older[0].fields[0], ("totp".into(), "legacy-secret".into()));
    assert!(read_csv(b"username,password\nalex,secret\n").is_err());
    assert!(read_csv(b"title,username,password\n,alex,secret\n").is_err());
}

#[test]
fn csv_export_preserves_formula_leading_values() {
    use rusty_vault::vault::{read_csv, write_csv};
    let mut entry = VaultEntry::new("=HYPERLINK(\"https://bad.test\")", "+SUM(1,1)", "", "-1+1");
    entry.notes = " @SUM(1,1)".into();
    entry.url = "https://example.com".into();
    let exported = write_csv(&[entry]).unwrap();
    let roundtrip = read_csv(&exported).unwrap();
    assert_eq!(roundtrip[0].service, "=HYPERLINK(\"https://bad.test\")");
    assert_eq!(roundtrip[0].username, "+SUM(1,1)");
    assert_eq!(roundtrip[0].password, "-1+1");
    assert_eq!(roundtrip[0].notes, " @SUM(1,1)");
    assert_eq!(roundtrip[0].url, "https://example.com");
}

#[test]
fn csv_export_preserves_formula_triggers_after_whitespace() {
    use rusty_vault::vault::{read_csv, write_csv};
    let whitespace = ["", " ", "\t", "\r", "\n", "\u{00a0}", "\u{2003}"];
    let triggers = ["=", "+", "-", "@"];
    let mut entries = Vec::new();
    for space in whitespace {
        for trigger in triggers {
            entries.push(VaultEntry::new(
                format!("{space}{trigger}1+1"),
                "user",
                "",
                "secret",
            ));
        }
    }
    let exported = write_csv(&entries).unwrap();
    let roundtrip = read_csv(&exported).unwrap();
    for (original, imported) in entries.iter().zip(roundtrip.iter()) {
        assert_eq!(original.service, imported.service);
    }
}

#[test]
fn csv_export_preserves_sign_prefixed_credentials() {
    use rusty_vault::vault::{read_csv, write_csv};
    for password in ["-Winter2025", "+secret", "@secret", "=literal", "'original"] {
        let entry = VaultEntry::new("Example", "+14155550123", "@handle", password);
        let imported = read_csv(&write_csv(&[entry]).unwrap()).unwrap();
        assert_eq!(imported[0].username, "+14155550123");
        assert_eq!(imported[0].email, "@handle");
        assert_eq!(imported[0].password, password);
    }
}

#[test]
fn api_keys_are_not_passwords_and_keep_their_csv_type() {
    let mut entry = VaultEntry::new("Example API", "", "", "1234");
    entry.kind = "API key".into();
    assert!(!entry.is_weak());
    let exported = rusty_vault::vault::write_csv(&[entry]).unwrap();
    let imported = rusty_vault::vault::read_csv(&exported).unwrap();
    assert_eq!(imported[0].kind, "API key");
    assert!(rusty_vault::vault::read_csv(b"title,type,password\nMissing key,API key,\n").is_err());
    assert!(
        rusty_vault::vault::read_csv(b"title,type,password\nUnsupported,Card,synthetic\n").is_err()
    );
}

#[test]
fn credential_debug_output_excludes_secrets() {
    let mut vault = Vault::new();
    let entry = VaultEntry::new("Example API", "private-account", "", "private-key-value");
    vault.add_entry(entry.clone());
    vault.update_entry(entry);
    let debug = format!("{:?}", vault.entries[0]);
    assert!(!debug.contains("private-key-value"));
    assert!(!debug.contains("private-account"));
    assert!(!format!("{:?}", vault.entries[0].history[0]).contains("private-key-value"));
}

#[test]
fn api_key_metadata_expiry_and_mixed_types_roundtrip_csv() {
    use rusty_vault::vault::{read_csv, write_csv};
    let mut api = VaultEntry::new("Example API", "", "", "SYNTHETIC-API-SECRET");
    api.kind = "API key".into();
    api.api_key = ApiKeyDetails {
        provider: "Example, Inc".into(),
        account: "Project \"one\"".into(),
        api_origin: "https://api.example.test:8443".into(),
        source_url: "https://example.test/settings/keys".into(),
    };
    api.url = "https://example.test/dashboard".into();
    api.expires_at = Some(
        chrono::DateTime::parse_from_rfc3339("2027-06-30T23:59:59+05:30")
            .unwrap()
            .with_timezone(&chrono::Utc),
    );
    api.tags = vec!["work".into(), "testing".into()];
    api.notes = "Two lines\nof synthetic notes".into();
    let login = VaultEntry::new("Login", "user", "", "SYNTHETIC-PASSWORD");
    let mut note = VaultEntry::new("A note", "", "", "");
    note.kind = "Secure note".into();
    note.notes = "Synthetic note".into();
    let entries = vec![api.clone(), login, note];
    let imported = read_csv(&write_csv(&entries).unwrap()).unwrap();
    assert_eq!(imported[0].api_key, api.api_key);
    assert_eq!(imported[0].expires_at, api.expires_at);
    assert_eq!(imported[0].password, api.password);
    assert_eq!(imported[0].url, api.url);
    assert_eq!(imported[0].notes, api.notes);
    assert_eq!(imported[0].tags, api.tags);
    assert!(imported[0].is_api_key() && imported[1].is_login());
    assert_eq!(imported[2].kind, "Secure note");
    let mut vault = Vault::new();
    vault.add_entry(api);
    for query in [
        "API key",
        "Example, Inc",
        "Project",
        "api.example.test:8443",
        "settings/keys",
    ] {
        assert_eq!(
            vault.search(query).len(),
            1,
            "Missing metadata search: {query}"
        );
    }
    assert!(vault.search("SYNTHETIC-API-SECRET").is_empty());
}

#[test]
fn api_key_csv_and_validation_reject_ambiguous_or_unsafe_metadata() {
    use rusty_vault::vault::read_csv;
    let entries = read_csv(b"name,api_key,provider,account,api_origin\nExample,SYNTHETIC-ONLY,Example,Work,https://api.example.test\n").unwrap();
    assert!(entries[0].is_api_key());
    assert_eq!(entries[0].password, "SYNTHETIC-ONLY");
    assert_eq!(entries[0].api_key.account, "Work");
    for csv in [
        b"title,password,api_key\nExample,one,two\n".as_slice(),
        b"title,type,password\nMissing key,API key,\n",
        b"title,api_key,expires_at\nExample,synthetic,2027-30-01\n",
    ] {
        assert!(read_csv(csv).is_err());
    }
    let mut entry = entries[0].clone();
    for origin in [
        "http://api.example.test",
        "https://api.example.test/",
        "https://api.example.test/v1",
        "https://api.example.test?key=synthetic",
        "https://api.example.test#fragment",
        "https://user:synthetic@api.example.test",
        "javascript:alert(1)",
        "not an origin",
    ] {
        entry.api_key.api_origin = origin.into();
        assert!(entry.validate().is_err(), "Accepted origin {origin}");
    }
    entry.api_key.api_origin.clear();
    assert!(entry.validate().is_ok());
    for page in [
        "file:///synthetic",
        "https://user:synthetic@example.test/keys",
        "example.test/keys",
    ] {
        entry.api_key.source_url = page.into();
        assert!(entry.validate().is_err());
        entry.api_key.source_url.clear();
        entry.url = page.into();
        assert!(entry.validate().is_err());
        entry.url.clear();
    }
}

#[test]
fn api_key_history_and_backup_preserve_encrypted_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("api.enc");
    let mut vault = Vault::new();
    let key = rusty_vault::crypto::derive_key("synthetic master password", &vault.salt).unwrap();
    let mut entry = VaultEntry::new("Synthetic API", "", "", "SYNTHETIC-OLD-KEY");
    entry.kind = "API key".into();
    entry.api_key.account = "SYNTHETIC-PRIVATE-PROJECT".into();
    entry.api_key.api_origin = "https://api.example.test".into();
    entry.expires_at = Some(entry.created_at);
    let original = entry.clone();
    vault.add_entry(entry.clone());
    vault.save_to_file(&path, &key).unwrap();
    entry.password = "SYNTHETIC-NEW-KEY".into();
    entry.api_key.api_origin = "https://v2.example.test".into();
    entry.expires_at = None;
    vault.update_entry(entry.clone());
    vault.save_to_file(&path, &key).unwrap();
    let (loaded, _) = Vault::load_from_file(&path, "synthetic master password").unwrap();
    assert!(loaded.entries[0].is_api_key());
    assert_eq!(loaded.entries[0].api_key, entry.api_key);
    assert_eq!(loaded.entries[0].password, entry.password);
    assert!(loaded.entries[0].expires_at.is_none());
    let history = &loaded.entries[0].history[0];
    assert_eq!(history.kind.as_deref(), Some("API key"));
    assert_eq!(history.api_key, original.api_key);
    assert_eq!(history.password, original.password);
    assert_eq!(history.expires_at, original.expires_at);
    let backup = path.with_extension("enc.bak");
    let (saved_backup, _) = Vault::load_from_file(&backup, "synthetic master password").unwrap();
    assert_eq!(saved_backup.entries[0].password, original.password);
    assert_eq!(saved_backup.entries[0].api_key, original.api_key);
    for file in [&path, &backup] {
        let encoded = std::fs::read_to_string(file).unwrap();
        assert!(!encoded.contains("SYNTHETIC-"));
        assert!(!encoded.contains("api.example.test"));
    }
}

#[test]
fn reads_version_two_entries_and_history_without_api_metadata() {
    use rusty_vault::crypto;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.enc");
    let mut vault = Vault::new();
    let mut entry = VaultEntry::new("Legacy note", "", "", "");
    entry.kind = "Secure note".into();
    entry.notes = "Old note".into();
    vault.add_entry(entry.clone());
    entry.notes = "Current note".into();
    vault.update_entry(entry);
    let mut entries = serde_json::to_value(&vault.entries).unwrap();
    let object = entries[0].as_object_mut().unwrap();
    object.remove("api_key");
    let revision = object.get_mut("history").unwrap()[0]
        .as_object_mut()
        .unwrap();
    for name in ["api_key", "kind", "expires_at"] {
        revision.remove(name);
    }
    let payload = serde_json::json!({"version":2,"entries":entries});
    let key = crypto::derive_key("synthetic old password", &vault.salt).unwrap();
    let mut envelope = crypto::encrypt(&key, &serde_json::to_vec(&payload).unwrap()).unwrap();
    envelope.salt = vault.salt.to_vec();
    std::fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
    let (loaded, _) = Vault::load_from_file(&path, "synthetic old password").unwrap();
    assert_eq!(loaded.entries[0].kind, "Secure note");
    assert_eq!(loaded.entries[0].api_key, ApiKeyDetails::default());
    assert!(loaded.entries[0].history[0].kind.is_none());
    assert_eq!(loaded.entries[0].history[0].notes, "Old note");
    assert!(!loaded.settings.browser_enabled);
}

#[test]
fn passphrase_uses_full_eff_wordlist() {
    let list: Vec<_> = include_str!("../assets/eff-wordlist.txt")
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    assert_eq!(list.len(), 7776);
    let phrase = rusty_vault::generator::generate_passphrase(7, "-", false);
    let words: Vec<_> = phrase.split('-').collect();
    assert_eq!(words.len(), 7);
    assert!(words.iter().all(|word| list.contains(word)));
}
