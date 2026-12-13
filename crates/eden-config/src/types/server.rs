use doku::Document;
use serde::Deserialize;
use std::{
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
};

use crate::{
    diagnostic::{RenderedDiagnostic, SourceContext},
    validation::Validate,
};

/// Where the Eden API server listens.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Server {
    /// The address to listen on.
    #[doku(as = "String", example = "127.0.0.1")]
    pub ip: IpAddr,

    /// The port to listen on.
    #[doku(example = "7590")]
    pub port: u16,

    /// Serves HTTPS with this certificate. Omit it to serve plain HTTP.
    #[doku(as = "Option<Tls>")]
    pub tls: Option<Tls>,
}

impl Server {
    pub const DEFAULT_IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    pub const DEFAULT_PORT: u16 = 7590;
}

impl Default for Server {
    fn default() -> Self {
        Self {
            ip: Self::DEFAULT_IP,
            port: Self::DEFAULT_PORT,
            tls: None,
        }
    }
}

impl Validate for Server {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        let Some(tls) = &self.tls else {
            return Ok(());
        };

        for (field, path) in [
            ("cert_file", &tls.cert_file),
            ("priv_key_file", &tls.priv_key_file),
        ] {
            if path.as_os_str().is_empty() {
                ctx.error(
                    &["server", "tls", field],
                    format_args!("Missing `{field}` path"),
                )
                .emit()?;
            }
        }
        Ok(())
    }
}

/// A certificate and private key in PEM format.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
pub struct Tls {
    /// Path to the certificate chain.
    #[doku(as = "String", example = "/etc/eden/tls/cert.pem")]
    pub cert_file: PathBuf,

    /// Path to the private key.
    #[doku(as = "String", example = "/etc/eden/tls/key.pem")]
    pub priv_key_file: PathBuf,
}
