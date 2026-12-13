use eden_config::{Config, LoadConfigError, RenderedDiagnostic};
use std::{net::IpAddr, path::Path};
use twilight_model::id::Id;

fn parse(source: &str) -> Result<Config, RenderedDiagnostic> {
    Config::from_toml(source, Path::new("eden.toml"))
}

fn parse_error(source: &str) -> String {
    match parse(source) {
        Ok(config) => panic!("expected an error, got {config:?}"),
        Err(diagnostic) => diagnostic.into_string(),
    }
}

#[test]
fn empty_file_uses_defaults() {
    let config = parse("").unwrap();
    assert_eq!(config, Config::default());
    assert!(config.background_jobs.enabled);
    assert_eq!(config.background_jobs.workers, 1);
    assert!(config.server.is_none());
    assert!(config.community.discord.is_none());
    assert!(config.setup.settings.allow_guests);
}

#[test]
fn parses_every_section() {
    let config = parse(
        r#"
        [background_jobs]
        enabled = false
        workers = 4

        [community]
        alias = "Example SMP"

        [community.discord]
        token = "abc123"
        guild_id = "123456789012345678"

        [community.discord.ids]
        alert_channel = "1"
        member = "2"
        contributor = "3"

        [database.primary]
        url = "postgres://localhost/eden"
        max_connections = 8

        [database.replica]
        url = "postgres://localhost:5431/eden"
        readonly = true

        [server]
        ip = "0.0.0.0"
        port = 8080

        [server.tls]
        cert_file = "cert.pem"
        priv_key_file = "key.pem"

        [setup.settings]
        allow_guests = false
        "#,
    )
    .unwrap();

    assert!(!config.background_jobs.enabled);
    assert_eq!(config.background_jobs.workers, 4);
    assert_eq!(config.community.alias, "Example SMP");

    let discord = config.community.discord.unwrap();
    assert_eq!(discord.token.expose(), "abc123");
    assert_eq!(discord.guild_id, Id::new(123456789012345678));
    assert_eq!(discord.ids.alert_channel, Some(Id::new(1)));
    assert_eq!(discord.ids.member, Some(Id::new(2)));
    assert_eq!(discord.ids.contributor, Some(Id::new(3)));

    assert_eq!(config.database.primary.max_connections.get(), 8);
    assert!(config.database.replica.unwrap().readonly);

    let server = config.server.unwrap();
    assert_eq!(server.ip, "0.0.0.0".parse::<IpAddr>().unwrap());
    assert_eq!(server.port, 8080);
    assert!(server.tls.is_some());

    assert!(!config.setup.settings.allow_guests);
}

#[test]
fn partial_sections_keep_other_defaults() {
    let config = parse("[database]\nstatement_timeout_secs = 30\n\n[server]\nport = 9000").unwrap();
    let defaults = Config::default();

    assert_eq!(config.database.common.statement_timeout_secs, 30);
    assert_eq!(
        config.database.common.connect_timeout_secs,
        defaults.database.common.connect_timeout_secs
    );
    assert_eq!(config.database.primary, defaults.database.primary);
    assert_eq!(config.server.unwrap().port, 9000);
}

#[test]
fn max_connections_defaults_to_three() {
    let config = parse("[database.primary]\nurl = \"postgres://localhost/eden\"").unwrap();
    assert_eq!(config.database.primary.max_connections.get(), 3);
}

#[test]
fn template_documents_every_section() {
    // The template holds placeholder values, so it is not loadable as it is.
    let template = Config::template();
    let document: toml_edit::DocumentMut = template.parse().expect("template should be valid TOML");

    for section in [
        "background_jobs",
        "community",
        "database",
        "server",
        "setup",
    ] {
        assert!(document.contains_key(section), "missing [{section}]");
    }
    assert!(template.contains("# Whether this process runs background jobs."));
}

#[test]
fn syntax_error_points_at_the_line() {
    let message = parse_error("[database\nprimary = 1");
    assert!(message.contains("eden.toml:1"), "{message}");
}

#[test]
fn unknown_type_is_reported_with_its_location() {
    let message = parse_error("[server]\nport = \"not a port\"");
    assert!(message.contains("eden.toml:2"), "{message}");
}

#[test]
fn zero_workers_is_rejected() {
    let message = parse_error("[background_jobs]\nworkers = 0");
    assert!(
        message.contains("`workers` must be at least 1"),
        "{message}"
    );
    assert!(message.contains("workers = 0"), "{message}");
}

#[test]
fn zero_max_connections_is_rejected() {
    let message = parse_error("[database.primary]\nurl = \"x\"\nmax_connections = 0");
    assert!(message.contains("eden.toml:3"), "{message}");
}

#[test]
fn writable_replica_is_rejected() {
    let message = parse_error(
        "[database.replica]\nurl = \"postgres://localhost:5431/eden\"\nreadonly = false",
    );
    assert!(message.contains("must be read-only"), "{message}");
    assert!(message.contains("readonly = false"), "{message}");
}

#[test]
fn replica_without_readonly_points_at_the_replica_table() {
    let message = parse_error("[database.replica]\nurl = \"postgres://localhost:5431/eden\"");
    assert!(message.contains("must be read-only"), "{message}");
    assert!(message.contains("eden.toml:"), "{message}");
}

#[test]
fn readonly_primary_is_rejected() {
    let message = parse_error("[database.primary]\nurl = \"x\"\nreadonly = true");
    assert!(
        message.contains("primary database must be writable"),
        "{message}"
    );
}

#[test]
fn blank_alias_is_rejected() {
    let message = parse_error("[community]\nalias = \"  \"");
    assert!(message.contains("alias must not be blank"), "{message}");
}

#[test]
fn empty_discord_token_is_rejected() {
    let message =
        parse_error("[community.discord]\ntoken = \"\"\nguild_id = \"123456789012345678\"");
    assert!(message.contains("Invalid Discord bot token"), "{message}");
    assert!(message.contains("must not be empty"), "{message}");
}

#[test]
fn discord_token_with_whitespace_is_rejected() {
    let message =
        parse_error("[community.discord]\ntoken = \"abc 123\"\nguild_id = \"123456789012345678\"");
    assert!(message.contains("no whitespace"), "{message}");
}

#[test]
fn discord_requires_a_guild() {
    let message = parse_error("[community.discord]\ntoken = \"abc\"");
    assert!(message.contains("guild_id"), "{message}");
}

#[test]
fn tls_paths_must_not_be_empty() {
    let message = parse_error("[server.tls]\ncert_file = \"\"\npriv_key_file = \"key.pem\"");
    assert!(message.contains("Missing `cert_file` path"), "{message}");

    let message = parse_error("[server.tls]\ncert_file = \"cert.pem\"\npriv_key_file = \"\"");
    assert!(
        message.contains("Missing `priv_key_file` path"),
        "{message}"
    );
}

#[test]
fn debug_output_hides_credentials() {
    let config = parse(
        "[community.discord]\ntoken = \"super-secret-token\"\nguild_id = \"1\"\n\n\
         [database.primary]\nurl = \"postgres://user:super-secret-password@localhost/eden\"",
    )
    .unwrap();

    let debug = format!("{config:?}");
    assert!(!debug.contains("super-secret"), "{debug}");
}

#[test]
fn load_reads_the_file_and_attaches_the_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("eden.toml");

    std::fs::write(&path, "[background_jobs]\nworkers = 2").unwrap();
    assert_eq!(Config::load(&path).unwrap().background_jobs.workers, 2);

    std::fs::write(&path, "[background_jobs]\nworkers = 0").unwrap();
    let report = Config::load(&path).unwrap_err();
    assert!(report.contains::<LoadConfigError>());
    let diagnostic = report.downcast_ref::<RenderedDiagnostic>().unwrap();
    assert!(diagnostic.as_str().contains("workers = 0"));

    let missing = Config::load(&dir.path().join("missing.toml")).unwrap_err();
    assert!(missing.downcast_ref::<RenderedDiagnostic>().is_none());
}
