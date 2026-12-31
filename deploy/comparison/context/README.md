# Comparison candidate build context

This directory is intentionally not committed with binaries. Run the bounded
offline lab build helper from the repository root before assembling the
comparison candidate image:

```sh
sh deploy/comparison/scripts/build-context.sh
```

The helper compiles the release `pikes`, `pikes-compat-lua` and
`pikes-compat-hypr` binaries with the existing `nested-presenter` feature
inside the bounded Docker lab (`./lab/run shell`) and writes `bin/*` plus
`context.lock`. The generated files are gitignored. The comparison reference
image uses no Pikes context; the candidate image verifies these hashes.
