//! The phone link's own certificate. Phones give their motion sensors to secure pages only, and
//! nobody hands out certificates for an address on a home network, so tangents makes its own: an
//! authority, made once and kept in the data folder, which the user installs on the phone, and a
//! certificate for the computer's address signed by it, made anew (its key too, in memory only)
//! each time the secure link starts.
//!
//! A phone that trusts the authority would trust whatever its key signs, so it can sign little:
//! its name constraints allow addresses on private networks only, and no host name (one that
//! cannot exist is allowed, which rules out all others), and it can make no further authority.
//! The key never leaves the folder: no route serves it, it is not logged, and on Unix only the
//! user can read the file.

use chrono::Datelike as _;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, PKCS_ECDSA_P256_SHA256, SanType,
};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::Digest as _;
use std::io::Write as _;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

const KEY: &str = "authority-key.der";
const CERT: &str = "authority.cer";
/// How long an address's certificate holds (phones refuse much longer ones).
const DAYS: i64 = 390;
const AUTHORITY_YEARS: i32 = 20;

/// What the secure link needs.
pub struct Secure {
    pub(super) config: Arc<rustls::ServerConfig>,
    /// The authority's certificate, for the phone to install.
    pub(super) authority: Vec<u8>,
}

struct Authority {
    key: KeyPair,
    der: Vec<u8>,
}

/// The certificate for `ip`, signed by the authority kept in `dir` (made if there is none).
pub fn secure(dir: &Path, ip: IpAddr) -> Result<Secure, String> {
    let a = authority(dir)?;
    let (der, key) = signed(&a, ip).map_err(|e| e.to_string())?;
    let chain = vec![CertificateDer::from(der), CertificateDer::from(a.der.clone())];
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .and_then(|c| c.with_no_client_auth().with_single_cert(chain, PrivatePkcs8KeyDer::from(key.serialize_der()).into()))
        .map_err(|e| e.to_string())?;
    Ok(Secure { config: Arc::new(config), authority: a.der })
}

fn authority(dir: &Path) -> Result<Authority, String> {
    if let (Ok(k), Ok(der)) = (std::fs::read(dir.join(KEY)), std::fs::read(dir.join(CERT)))
        && let Ok(key) = KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(k), &PKCS_ECDSA_P256_SHA256)
    {
        return Ok(Authority { key, der });
    }
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| e.to_string())?;
    let der = authority_params(&key).self_signed(&key).map_err(|e| e.to_string())?.der().to_vec();
    let keep = || {
        std::fs::create_dir_all(dir)?;
        private(&dir.join(KEY), &key.serialize_der())?;
        std::fs::write(dir.join(CERT), &der)
    };
    keep().map_err(|e: std::io::Error| format!("its certificate could not be kept: {e}"))?;
    Ok(Authority { key, der })
}

/// Writes a file only the user can read.
fn private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // (A file there already keeps its mode: it goes first.)
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(bytes)
}

/// Valid from yesterday (a phone's clock may be behind).
fn dated(until: impl Fn(chrono::NaiveDate) -> chrono::NaiveDate) -> CertificateParams {
    let today = chrono::Utc::now().date_naive();
    let day = |d: chrono::NaiveDate| rcgen::date_time_ymd(d.year(), d.month() as u8, d.day() as u8);
    let mut p = CertificateParams::default();
    p.not_before = day(today - chrono::Days::new(1));
    p.not_after = day(until(today));
    p
}

fn authority_params(key: &KeyPair) -> CertificateParams {
    let mut p = dated(|d| chrono::NaiveDate::from_ymd_opt(d.year() + AUTHORITY_YEARS, 1, 1).unwrap_or(d));
    // Its own name, so that one made anew is not taken for the old one.
    let own: String = sha2::Sha256::digest(key.public_key_raw()).iter().take(3).map(|b| format!("{b:02x}")).collect();
    p.distinguished_name.push(DnType::CommonName, format!("tangents phone link {own}"));
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let v4 = |a, n| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix(a, n));
    let v6 = |first, n| GeneralSubtree::IpAddress(CidrSubnet::from_v6_prefix(std::net::Ipv6Addr::new(first, 0, 0, 0, 0, 0, 0, 0).octets(), n));
    p.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            v4([10, 0, 0, 0], 8),
            v4([172, 16, 0, 0], 12),
            v4([192, 168, 0, 0], 16),
            v4([169, 254, 0, 0], 16),
            v4([127, 0, 0, 0], 8),
            v6(0xfc00, 7),
            GeneralSubtree::DnsName("tangents.invalid".into()),
        ],
        excluded_subtrees: Vec::new(),
    });
    p
}

fn signed(a: &Authority, ip: IpAddr) -> Result<(Vec<u8>, KeyPair), rcgen::Error> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
    let mut p = dated(|d| d + chrono::Days::new(DAYS as u64));
    p.distinguished_name.push(DnType::CommonName, "tangents");
    p.subject_alt_names = vec![SanType::IpAddress(ip)];
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    p.use_authority_key_identifier_extension = true;
    let der = p.signed_by(&key, &Issuer::new(authority_params(&a.key), &a.key))?.der().to_vec();
    Ok((der, key))
}

#[cfg(test)]
#[path = "cert_tests.rs"]
pub(super) mod tests;
