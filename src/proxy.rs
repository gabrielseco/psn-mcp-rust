//! Which proxies may say who the caller is. Rate limits count by that address.

use laravel::config::Section;

#[derive(Clone, Section)]
pub struct Proxies {
    /// IP addresses, networks such as `10.0.0.0/8`, or `*` for whoever connects.
    /// Empty means no forwarded address is believed.
    #[env("TRUSTED_PROXIES", separator = ",")]
    pub trusted: Vec<String>,
}
