//! Whether an HTTPS request failed because the server's certificate was refused, which
//! [`crate`] asks so that the reader is told so rather than that the site could
//! not be reached. It only reads an error: who is trusted is the fetch agent's business.

/// Whether `error` is the TLS library refusing the certificate, for whatever reason
/// (expired, issued by nobody trusted, issued for another name, revoked).
///
/// Read from the typed error, never its words, which differ by platform. `ureq` hands a
/// handshake failure up as an I/O error carrying the `rustls` one.
pub(crate) fn refused(error: &ureq::Error) -> bool {
    let tls = match error {
        ureq::Error::Rustls(error) => Some(error),
        ureq::Error::Io(error) => error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    matches!(tls, Some(rustls::Error::InvalidCertificate(_)))
}

#[cfg(test)]
mod tests {
    //! Against real TLS servers on the loopback. The certificates in `tests/fixtures/tls`
    //! are made up for this: an authority nobody trusts, and what it signed for 127.0.0.1.

    use super::refused;
    use crate::{fetch_document, FetchError};
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    const AUTHORITY: &str = include_str!("../../tests/fixtures/tls/ca.pem");
    const VALID: &str = include_str!("../../tests/fixtures/tls/valid.pem");
    const EXPIRED: &str = include_str!("../../tests/fixtures/tls/expired.pem");
    const WRONG_HOST: &str = include_str!("../../tests/fixtures/tls/wrong-host.pem");
    const SELF_SIGNED: &str = include_str!("../../tests/fixtures/tls/self-signed.pem");
    const KEY: &str = include_str!("../../tests/fixtures/tls/server-key.pem");

    /// Serve one HTTPS connection with `certificate`, and give its address.
    fn serve_once(certificate: &str) -> String {
        let chain =
            vec![CertificateDer::from_pem_slice(certificate.as_bytes()).expect("certificate")];
        let key = PrivateKeyDer::from_pem_slice(KEY.as_bytes()).expect("key");
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("protocols")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("server configuration");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = listener.local_addr().expect("local address");
        std::thread::spawn(move || {
            let (socket, _) = listener.accept()?;
            let connection =
                rustls::ServerConnection::new(Arc::new(config)).map_err(std::io::Error::other)?;
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let _ = stream.read(&mut [0u8; 2048])?;
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
        });
        format!("https://{address}/page.md")
    }

    /// A client that trusts the made-up authority and nothing else.
    fn trusting_the_authority() -> ureq::Agent {
        let authority = ureq::tls::Certificate::from_pem(AUTHORITY.as_bytes()).expect("authority");
        ureq::Agent::config_builder()
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::new_with_certs(&[authority]))
                    .build(),
            )
            .build()
            .new_agent()
    }

    /// The control for the refusals below: with this authority a good certificate passes,
    /// so each of them is about the one thing wrong with its certificate.
    #[test]
    fn a_good_certificate_from_a_trusted_authority_is_accepted() {
        let response = trusting_the_authority().get(serve_once(VALID)).call();
        assert!(response.is_ok(), "{response:?}");
    }

    #[test]
    fn expired_self_signed_and_wrong_host_are_certificate_refusals() {
        for (fault, certificate) in [
            ("expired", EXPIRED),
            ("self-signed", SELF_SIGNED),
            ("wrong host", WRONG_HOST),
        ] {
            let error = trusting_the_authority()
                .get(serve_once(certificate))
                .call()
                .expect_err(fault);
            assert!(refused(&error), "{fault}: {error:?}");
        }
    }

    /// The same through the application's own fetch, against the machine's trust store,
    /// which holds none of these.
    #[test]
    fn an_import_refuses_an_untrusted_certificate_and_names_it() {
        for (fault, certificate) in [
            ("issued by an unknown authority", VALID),
            ("expired", EXPIRED),
            ("self-signed", SELF_SIGNED),
            ("wrong host", WRONG_HOST),
        ] {
            let result = fetch_document(&serve_once(certificate));
            assert!(
                matches!(result, Err(FetchError::Certificate(_))),
                "{fault}: {result:?}"
            );
        }
    }

    #[test]
    fn a_connection_that_fails_otherwise_is_not_one() {
        // A plain HTTP answer to a TLS greeting: a failed handshake with no certificate.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = listener.local_addr().expect("local address");
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept()?;
            let _ = socket.read(&mut [0u8; 2048])?;
            socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
        });
        let result = fetch_document(&format!("https://{address}/"));
        assert!(
            matches!(result, Err(FetchError::Transport(_))),
            "{result:?}"
        );
    }
}
