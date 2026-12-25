## Development Philosophy

- Refinel is developed by AI without humans reading the code, so prioritize mechanisms that let AI modify code safely.
- Enforce correctness and invariants through the compiler, type system, and static checks in code rather than relying on human review or informal conventions.
- When introducing new constraints or preventing recurring mistakes, codify them as compiler-enforced types, lints, or automated static checks whenever possible.

## UI Design

- AI handles structure generation, data, and logic, while humans handle spatial, temporal, and visual tuning.
  - Do not provide a GUI for areas beyond what humans handle.
- Do not wrap elements with borders.
- Do not place secondary text underneath primary text.
- Do not use the same color or hue for a background as its text.
- Hide internal mechanics and implementation details from the UI so designers can use the app comfortably.
  - Never display Lisp-like DSLs, S-expressions, internal tool names, or internal keyword syntax in the UI.
- Save edits in real time by default, and omit Apply or Save buttons whenever possible.
- Provide only one entry point per feature by default.
  - Add additional entry points for the same feature only when explicitly requested by the user.
- When adding a new feature, do not force it onto the existing layout; design the best overall UI/UX with the new feature included.
  - If that requires changing the UI/UX of existing features, propose the changes and get user confirmation before implementing them.

## Writing for Humans

- Avoid parentheses unless truly necessary.
- Include only essential information.

## Testing and Visual Verification

- Follow the procedure in `.agents/skills/testing/SKILL.md` when testing or verifying features.
- Whenever you change UI behavior or appearance, launch the real app, take screenshots, and visually inspect them.
- Use `scripts/dev-studio.sh studio <file.rfl> --port 4190` when manually launching Studio for verification.
- `scripts/dev-studio.sh` builds the `.app` bundle with a fixed signing identity to avoid repeated Keychain prompts.
- In Studio launched via `scripts/dev-studio.sh`, press `Cmd+R` or `Ctrl+R` to rebuild and restart.

## Performance

- Whenever making changes to improve performance, always run benchmarks before and after and adopt the change only after confirming an actual improvement.

## Capabilities

- Name capabilities in the `<target>/<action>` format, such as `clipboard/copy` and `haptics/impact`.

## Rendering Engine

- Follow established conventions from SwiftUI, Compose, and the Web when defining or changing rendering engine specifications.
  - Prefer standard behavior, property names, and default values over Refinel-specific inventions so the engine matches familiar mental models and maps cleanly to native targets.
