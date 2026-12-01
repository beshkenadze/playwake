# Playwake project rules

- Keep product behavior in the shared Playwake core. Reuse it across platforms for streaming, input, settings, and other shared features.
- Provide the same features on every supported platform. Adapt the interface to the screen size, input methods, and platform conventions.
- Allow a feature to differ or be unavailable when the platform imposes a concrete limitation. Document the limitation and keep the shared behavior wherever the platform supports it.
- Use native build hosts for builds and tests that compile code. Run Linux x86-64 jobs on native x86-64 Linux hardware. Use Xcode on macOS for Apple targets.
