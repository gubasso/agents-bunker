//! TLS to the services.

use std::io;
use std::sync::Arc;

use rustls::crypto::aws_lc_rs::default_provider;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, Error, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

/// What the library says where a server shows the certificate of an authority itself, and
/// the same in plain words.
const SELF_SIGNED: (&str, &str) = (
    "Other(OtherError(CaUsedAsEndEntity))",
    "it is the certificate of an authority itself, such as a self-signed one",
);

/// The way to a service over `https`. Nothing turns the check of a certificate off.
/// SATISFIES answers:untrusted-server-gets-no-request
#[derive(Clone)]
pub struct Tls {
    connector: TlsConnector,
    has_authorities: bool,
}

impl Tls {
    /// Trusts these authorities, and no other one.
    pub fn new(authorities: Vec<CertificateDer<'static>>) -> Option<Self> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(authorities);
        let has_authorities = !roots.is_empty();
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()));
        let config = config.with_safe_default_protocol_versions().ok()?;
        let config = config.with_root_certificates(roots).with_no_client_auth();
        Some(Self {
            connector: Arc::new(config).into(),
            has_authorities,
        })
    }

    /// Ends with an error, and sends nothing of a request, where the certificate is not
    /// one for this host from an authority.
    pub async fn connect(&self, host: &str, stream: TcpStream) -> io::Result<TlsStream<TcpStream>> {
        let name = host.trim_matches(['[', ']']).to_owned();
        let name = ServerName::try_from(name).map_err(io::Error::other)?;
        self.connector.connect(name, stream).await
    }

    /// Why the gateway does not trust a service, where this is what the error says.
    pub fn distrust(&self, name: &str, error: &io::Error) -> Option<String> {
        let error = error.get_ref()?.downcast_ref::<Error>()?;
        matches!(error, Error::InvalidCertificate(_)).then(|| {
            if self.has_authorities {
                let error = error.to_string().replace(SELF_SIGNED.0, SELF_SIGNED.1);
                return format!("the gateway does not trust the service {name}: {error}");
            }
            format!(
                "the gateway found no certificate authority, so it trusts no service over `https`, \
                also not {name}: correct `SSL_CERT_FILE` or `SSL_CERT_DIR` where one is set, or \
                else install the authorities of the system, and then start the gateway again"
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rustls::CertificateError;
    use rustls::client::WebPkiServerVerifier;
    use rustls::client::danger::ServerCertVerifier as _;
    use rustls::pki_types::UnixTime;
    use rustls::pki_types::pem::PemObject as _;

    use super::*;

    /// A made-up certificate for `localhost`, which signed itself. Its key is gone.
    const OWN: &[u8] = b"\
-----BEGIN CERTIFICATE-----
MIIBkzCCATmgAwIBAgIULs9XDhVoP9VyUpBi56viqmYgZ6EwCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJbG9jYWxob3N0MB4XDTI2MTIzMTA4MTI0NVoXDTI3MDEwMjA4MTI0NVowFDESMBAGA1UEAwwJbG9jYWxob3N0MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEfHHoYBJK8L8jxqNjZSB0fGFJhAcvheYkwjLHqMRHTp/9NhpM1qkbxrU/7IR+empG2SvAGZoII62b3vCJX3WVFaNpMGcwHQYDVR0OBBYEFBPsVk8bO/xE1jtEc7xDZ9BMw1JPMB8GA1UdIwQYMBaAFBPsVk8bO/xE1jtEc7xDZ9BMw1JPMA8GA1UdEwEB/wQFMAMBAf8wFAYDVR0RBA0wC4IJbG9jYWxob3N0MAoGCCqGSM49BAMCA0gAMEUCIFUzqIRGq/6XvKEXFpc51Otj8VaO6CzmgJ23cv6yBVAaAiEA2cRPgxQEErLWvcVjC0cegvzxQc3+AYaKKSAGvCwg578=
-----END CERTIFICATE-----
";

    /// VERIFIES answers:untrusted-server-gets-no-request
    #[test]
    fn a_self_signed_certificate_has_a_plain_reason() {
        let own = CertificateDer::from_pem_slice(OWN).expect("a certificate");
        let mut roots = RootCertStore::empty();
        roots.add(own.clone()).expect("an authority");
        let provider = Arc::new(default_provider());
        let verifier = WebPkiServerVerifier::builder_with_provider(roots.into(), provider);
        let verifier = verifier.build().expect("a verifier");
        let name = ServerName::try_from("localhost").expect("a name");
        // An hour after the start of the certificate.
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_798_708_365));
        let error = verifier.verify_server_cert(&own, &[], &name, &[], now);
        let error = io::Error::other(error.expect_err("no trust"));
        let mut tls = Tls::new(Vec::new()).expect("TLS");
        tls.has_authorities = true;
        assert_eq!(
            tls.distrust("demo", &error).as_deref(),
            Some(
                "the gateway does not trust the service demo: \
                invalid peer certificate: \
                it is the certificate of an authority itself, such as a self-signed one"
            )
        );
    }

    /// VERIFIES answers:untrusted-server-gets-no-request
    #[test]
    fn a_host_with_no_authority_is_not_the_fault_of_the_service() {
        let mut tls = Tls::new(vec![CertificateDer::from_slice(b"no certificate")]).expect("TLS");
        let unknown = Error::InvalidCertificate(CertificateError::UnknownIssuer);
        let unknown = io::Error::other(unknown);
        let why = tls.distrust("demo", &unknown).expect("a reason");
        for part in ["found no certificate authority", "SSL_CERT_DIR", "demo"] {
            assert!(why.contains(part), "{why}");
        }

        tls.has_authorities = true;
        let why = tls.distrust("demo", &unknown).expect("a reason");
        assert!(why.contains("does not trust the service demo: "), "{why}");
        assert!(why.contains("certificate"), "{why}");

        for other in [
            io::Error::other(Error::HandshakeNotComplete),
            io::ErrorKind::ConnectionRefused.into(),
        ] {
            assert_eq!(tls.distrust("demo", &other), None, "{other}");
        }
    }
}
