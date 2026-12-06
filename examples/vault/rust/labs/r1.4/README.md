# Owned fields in a struct

Finish `Package::label` and `rename` in `lib.rs`:

1. `Package::label(&self) -> String` returns `"<name> <version>"` without
   taking ownership of `self`.
2. `rename(pkg: Package, name: String) -> Package` returns a `Package` with the
   new `name` while moving the original `version` without cloning it.

Run `opsi --vault examples/vault check rust r1.4 --no-record` (or `sh check.sh`
in this folder) to test your solution.
