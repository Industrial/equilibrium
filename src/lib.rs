//! equilibrium: drive a network of repositories to dependency equilibrium.
//!
//! The source is Voltaic (`src/*.vlt`); `build.rs` compiles it into `OUT_DIR`
//! and these `include!`s are the only Rust in the library.

// Lints on the *shape* of Voltaic's emitted Rust, not on decisions in the
// source (the set the Voltaic tools in Industrial/nixos-dotfiles allow).
#![allow(
    clippy::match_like_matches_macro,
    clippy::assign_op_pattern,
    clippy::no_effect,
    clippy::unused_unit,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::manual_flatten,
    clippy::just_underscores_and_digits,
    clippy::redundant_closure,
    clippy::needless_borrow,
    clippy::needless_borrows_for_generic_args,
    clippy::field_reassign_with_default
)]

macro_rules! voltaic {
    ($name:ident) => {
        pub mod $name {
            include!(concat!(env!("OUT_DIR"), "/", stringify!($name), ".rs"));
        }
    };
}

// Shared: change each in its own pull request.
voltaic!(error);
voltaic!(model);
voltaic!(run);
voltaic!(caps);

// One owner each (see docs/plan.md): parallel work never shares a file.
voltaic!(config);
voltaic!(version);
voltaic!(graph);
voltaic!(proc);
voltaic!(git);
voltaic!(forge);
voltaic!(github);
voltaic!(registry);
voltaic!(sim);
voltaic!(lane);
voltaic!(marker);
voltaic!(fix);
voltaic!(policy);
voltaic!(cli);
voltaic!(agent);
voltaic!(out);
voltaic!(eco);
voltaic!(eco_cargo);
voltaic!(eco_nix);
voltaic!(eco_npm);
voltaic!(eco_uv);
voltaic!(planner);
voltaic!(executor);
voltaic!(observe);
voltaic!(report);
voltaic!(pass);
voltaic!(workspace);
voltaic!(token);


// The model-based test and the interleavings: test-only (proptest is a
// dev-dependency).
#[cfg(test)]
voltaic!(model_tests);

voltaic!(release);
voltaic!(metrics);

voltaic!(doctor);

voltaic!(app);
