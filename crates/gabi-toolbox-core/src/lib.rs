mod catalog;
mod install;
mod launcher;
mod release;
mod remote;
mod state;
mod version;
pub use catalog::*;
pub use launcher::*;
pub use state::*;
pub fn is_newer(new: &str, old: &str) -> bool {
    matches!((semver::Version::parse(new),semver::Version::parse(old)),(Ok(n), Ok(o)) if n>o)
}
pub use release::*;
pub const TITLE: &str = "Gabi's Toolbox";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROJECTS: &str = "https://github.com/vgabi94?tab=repositories";
#[cfg(test)]
mod tests;
