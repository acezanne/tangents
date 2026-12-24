use super::*;
use rustls::client::danger::ServerCertVerifier as _;

/// Whether a phone that installed `authority` takes `leaf` for `ip`.
fn takes(authority: &[u8], leaf: Vec<u8>, ip: IpAddr) -> Result<(), String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(authority.to_vec())).unwrap();
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let v = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), ring).build().unwrap();
    v.verify_server_cert(&CertificateDer::from(leaf), &[], &ip.into(), &[], rustls::pki_types::UnixTime::now()).map(|_| ()).map_err(|e| e.to_string())
}

/// A client's TLS settings with `authority` installed.
pub(crate) fn trusting(authority: &[u8]) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(authority.to_vec())).unwrap();
    let c = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()));
    Arc::new(c.with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth())
}

#[test]
fn the_authority_is_kept_and_signs_private_addresses_only() {
    let dir = crate::tempdir::TempDir::new("phone-cert");
    let (home, public): (IpAddr, IpAddr) = ("192.168.1.20".parse().unwrap(), "93.184.216.34".parse().unwrap());
    let a = authority(&dir).unwrap();
    takes(&a.der, signed(&a, home).unwrap().0, home).unwrap();
    // Its key, stolen, is worth nothing on the internet: an address or a name.
    assert!(takes(&a.der, signed(&a, public).unwrap().0, public).is_err());
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
    let named = CertificateParams::new(vec!["example.com".to_string(), home.to_string()]).unwrap();
    let named = named.signed_by(&key, &Issuer::new(authority_params(&a.key), &a.key)).unwrap().der().to_vec();
    assert!(takes(&a.der, named, home).is_err());
    // Another start, another address: what the phone installed still counts.
    let again = authority(&dir).unwrap();
    assert_eq!(again.der, a.der);
    let other: IpAddr = "10.0.0.7".parse().unwrap();
    takes(&a.der, signed(&again, other).unwrap().0, other).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(dir.join(KEY)).unwrap().permissions().mode() & 0o077, 0);
    }
}
