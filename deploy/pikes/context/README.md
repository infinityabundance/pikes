# Pikes deployment build context

This directory is intentionally not committed with binaries. Run the bounded
offline lab build helper from the repository root before assembling the
deployment image:

```sh
sh deploy/pikes/scripts/build-context.sh
```

The helper compiles the release `pikes`, `pikes-compat-lua` and
`pikes-compat-hypr` binaries with the existing `nested-presenter` feature
inside the bounded Docker lab (`./lab/run shell`) and writes:

- `bin/pikes`, `bin/pikes-compat-lua`, `bin/pikes-compat-hypr`
- `context.lock` with SHA-256 values, Cargo.lock SHA-256 and Rust version

`deploy/pikes/Dockerfile` refuses to build if these files are absent or any
hash/feature marker does not match. The generated files are gitignored.
