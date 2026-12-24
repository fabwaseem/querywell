// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::TlsMode;
use crate::error::{AppError, ErrorKind, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::sync::Arc;

/// Certificates the system trusts, plus the user's own CA file if there is one.
pub fn roots(ca_path: &str) -> Result<Vec<CertificateDer<'static>>> {
    let mut certs = rustls_native_certs::load_native_certs().certs;
    if !ca_path.trim().is_empty() {
        let pem = std::fs::read(ca_path).map_err(|e| {
            AppError::new(ErrorKind::Tls, "The CA certificate file could not be read.")
                .hint("Check the path in the connection settings.")
                .detail(e)
        })?;
        let extra: Vec<_> = CertificateDer::pem_slice_iter(&pem)
            .filter_map(|c| c.ok())
            .collect();
        if extra.is_empty() {
            return Err(AppError::new(
                ErrorKind::Tls,
                "That CA file has no PEM certificate in it.",
            )
            .hint("Choose a .pem or .crt file that starts with BEGIN CERTIFICATE."));
        }
        certs.extend(extra);
    }
    Ok(certs)
}

/// `ring` lacks post-quantum key exchange, but the alternative needs a C toolchain to build.
#[allow(deprecated)]
pub fn client_config(mode: TlsMode, ca_path: &str) -> Result<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| AppError::new(ErrorKind::Tls, "TLS could not start.").detail(e))?;
    if mode == TlsMode::Verify {
        let mut store = RootCertStore::empty();
        store.add_parsable_certificates(roots(ca_path)?);
        Ok(builder.with_root_certificates(store).with_no_client_auth())
    } else {
        Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Unchecked(provider)))
            .with_no_client_auth())
    }
}

/// Encrypts without checking who is on the other end. The interface says so wherever this
/// mode can be chosen.
#[derive(Debug)]
struct Unchecked(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Spells out the usual causes of a failed connection.
pub fn connect_error(e: impl std::fmt::Display, host: &str, port: u16) -> AppError {
    let text = e.to_string();
    let low = text.to_lowercase();
    let err = if low.contains("certificate") || low.contains("tls") || low.contains("ssl") {
        AppError::new(ErrorKind::Tls, "A secure connection to the server could not be made.")
            .hint("Check the TLS mode. If the server uses its own CA, add the CA file in the connection settings.")
    } else if low.contains("refused") || low.contains("os error 10061") {
        AppError::new(
            ErrorKind::Connect,
            format!("Nothing is accepting connections at {host}:{port}."),
        )
        .hint("Check the host and port, and that the server is running.")
    } else if low.contains("no such host") || low.contains("lookup") || low.contains("11001") {
        AppError::new(
            ErrorKind::Connect,
            format!("The host name {host} could not be found."),
        )
        .hint("Check the spelling, your internet connection, and any VPN.")
    } else if low.contains("timed out") || low.contains("timeout") || low.contains("10060") {
        AppError::new(
            ErrorKind::Connect,
            format!("{host}:{port} did not answer in time."),
        )
        .hint("A firewall may be blocking it, or it may need a VPN or SSH tunnel.")
    } else if low.contains("10054") || low.contains("reset") || low.contains("closed") {
        AppError::new(
            ErrorKind::Connect,
            format!("The server at {host}:{port} answered, then closed the connection."),
        )
        .hint("It may be restarting, full, or not this kind of database. Check its log, then try again.")
    } else {
        AppError::new(
            ErrorKind::Connect,
            format!("Could not connect to {host}:{port}."),
        )
        .hint("Check the connection settings and try again.")
    };
    err.detail(text)
}
