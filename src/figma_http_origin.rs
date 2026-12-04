//! owner: Figma request origin and public address policy; allowed imports:
//! URL, DNS and IP types; forbidden imports: credentials, file I/O and response
//! parsing; callers/tests: Figma HTTP client; verification: origin/IP fixtures.
use std::net::IpAddr;
use ureq::{
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::NextTimeout,
    },
    Error,
};
use url::Url;

#[derive(Debug)]
pub(crate) struct Origin;

impl Origin {
    pub(crate) fn check(url: &Url, authenticated: bool) -> Result<(), &'static str> {
        let trusted = "Figma API URL must use the trusted HTTPS origin.";
        let public = "Figma asset URL must be public HTTPS.";
        let Some(host) = url.host_str() else {
            return Err(if authenticated { trusted } else { public });
        };
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
            return Err(if authenticated { trusted } else { public });
        }
        if authenticated {
            return if host == "api.figma.com" && url.port_or_known_default() == Some(443) {
                Ok(())
            } else {
                Err(trusted)
            };
        }
        let host = host.trim_end_matches('.');
        if host == "localhost"
            || [".localhost", ".local", ".internal"]
                .iter()
                .any(|s| host.ends_with(s))
        {
            return Err("Figma asset URL must not target a local host.");
        }
        if let Ok(address) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            if !Self::is_public(address) {
                return Err("Figma asset URL must not target a private address.");
            }
        }
        Ok(())
    }

    fn is_public(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(ip) => {
                let [a, b, c, _] = ip.octets();
                !(ip.is_private()
                    || ip.is_loopback()
                    || ip.is_link_local()
                    || ip.is_documentation()
                    || matches!(
                        (a, b, c),
                        (0 | 224..=255, _, _)
                            | (100, 64..=127, _)
                            | (192, 0, 0)
                            | (192, 88, 99)
                            | (198, 18..=19, _)
                    ))
            }
            IpAddr::V6(ip) => {
                let [a, b, ..] = ip.segments();
                (0x2000..=0x3fff).contains(&a)
                    && !matches!(
                        (a, b),
                        (0x2001, 0..=0x1ff | 0x0db8) | (0x2002, _) | (0x3fff, 0..=0x0fff)
                    )
            }
        }
    }
}

impl Resolver for Origin {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if addresses
            .iter()
            .all(|address| Self::is_public(address.ip()))
        {
            Ok(addresses)
        } else {
            Err(Error::HostNotFound)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticated_requests_stay_on_figma_origin() {
        assert!(Origin::check(
            &Url::parse("https://api.figma.com:443/v1/files/key").unwrap(),
            true
        )
        .is_ok());
        for url in [
            "http://api.figma.com",
            "https://api.figma.com:81",
            "https://api.figma.com.evil.test",
            "https://api.figma.com@other.test",
            "https://someone@api.figma.com",
        ] {
            assert!(
                Origin::check(&Url::parse(url).unwrap(), true).is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn unsigned_assets_still_require_public_addresses() {
        for host in [
            "127.0.0.1",
            "169.254.169.254",
            "172.16.1.1",
            "100.70.2.1",
            "192.0.2.1",
            "[::ffff:127.0.0.1]",
            "[fc00::1]",
            "[2001:db8::1]",
            "test.internal",
        ] {
            assert!(
                Origin::check(&Url::parse(&format!("https://{host}/file")).unwrap(), false)
                    .is_err(),
                "{host}"
            );
        }
        assert!(Origin::check(
            &Url::parse("https://images.example.com/path").unwrap(),
            false
        )
        .is_ok());
        assert!(Origin::is_public("1.1.1.1".parse().unwrap()));
        assert!(Origin::is_public("2606:4700::1111".parse().unwrap()));
    }
}
