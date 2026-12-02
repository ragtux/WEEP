"""fixture-tests.py <fixture dir>: after make-fixture.py, for the run-icon and code-vision probes
(M10 pass, Smart Mode): a src/lib.rs with a doctest, a trait with two impls and a test module with
a nested one, a `harness = false` bench, and rust-analyzer's reference lenses on (with proc macros
off) in .fleet/settings.json. Not part of the common fixture: it changes the tree and Cargo.toml."""
import os
import sys

F = sys.argv[1]
LIB = '''//! A library beside the binary: tests, a doctest, a trait with two impls.

/// Adds two numbers.
///
/// ```
/// assert_eq!(probe_fixture::add(1, 2), 3);
/// ```
pub fn add(left: i32, right: i32) -> i32 {
    left + right
}

pub trait Shape {
    fn area(&self) -> f64;
}

pub struct Square(pub f64);
pub struct Circle(pub f64);

impl Shape for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
}

impl Shape for Circle {
    fn area(&self) -> f64 {
        3.14 * self.0 * self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds() {
        let second = add(1, 2);
        assert_eq!(second, 3);
    }

    #[test]
    #[ignore]
    fn ignored() {
        assert_eq!(add(2, 2), 5);
    }

    mod nested {
        #[test]
        fn inner() {
            assert!(true);
        }
    }
}
'''
os.makedirs(os.path.join(F, "benches"), exist_ok=True)
os.makedirs(os.path.join(F, ".fleet"), exist_ok=True)
open(os.path.join(F, "src", "lib.rs"), "w").write(LIB)
open(os.path.join(F, "benches", "b.rs"), "w").write(
    'fn main() {\n    println!("bench {}", probe_fixture::add(1, 2));\n}\n')
open(os.path.join(F, "Cargo.toml"), "a").write('\n[[bench]]\nname = "b"\nharness = false\n')
open(os.path.join(F, ".fleet", "settings.json"), "w").write(
    '{\n  "rust-analyzer.procMacro.enable": false,\n  "rust-analyzer.lens.references.adt.enable": true,\n'
    '  "rust-analyzer.lens.references.trait.enable": true\n}\n')
