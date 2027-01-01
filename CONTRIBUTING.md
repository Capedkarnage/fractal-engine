# Contributing to Fractal Engine

Thank you for your interest in contributing to Fractal Engine!

## Licensing for Contributions

Fractal Engine uses a multi-license setup so the editor and runtime remain open-source while games built with the engine remain 100% owned by their creators:

- **Editor code:** GPLv3 (`GPL-3.0-only`)
- **Engine runtime & in-game UI:** MPL-2.0 (`MPL-2.0`)
- **Script library & build glue (`script-library/`, `src/build.rs`):** MIT (`MIT`)

By submitting a pull request or contribution to this repository, you agree that your contributions will be licensed under the same license as the component or file you modify or add to.

### Adding New Files

When creating a new `.rs` file, please include the matching SPDX license header on the first line:

- Editor files: `// SPDX-License-Identifier: GPL-3.0-only`
- Runtime and in-game UI files: `// SPDX-License-Identifier: MPL-2.0`
- Script library or build glue files: `// SPDX-License-Identifier: MIT`

## Pull Request Checklist

1. Keep editor-only features separated from the engine runtime so exported games do not pull in GPLv3 editor code.
2. Run `cargo test --all-features` and verify that existing tests pass before submitting.
3. Run `cargo fmt` to format the code to the engines standard.
4. Keep pull requests focused on a single feature or fix.
