# Store FreeDict language pairs as per-pair SQLite databases imported from dictd packages

FreeDict publishes bilingual dictionaries dynamically via `freedict-database.json` in multiple formats (`dictd`, `stardict`, TEI XML `src`, `slob`). We fetch the catalog dynamically (cached locally for offline status checks) and download `dictd` `.tar.xz` releases, importing each directed language pair into an atomic SQLite file at `$XDG_DATA_HOME/altumflow/freedict/<src>-<dst>.db` using the already-bundled `rusqlite`.

## Consequences

- Each directed language pair is self-contained as a single `.db` file (with metadata such as downloaded version), simplifying readiness checks, size reporting, atomic updates, deletion, and O(log N) case-insensitive lookup without runtime `.dict.dz` decompression or XML parsing.
- Local storage and lookup semantics stay consistent with local ECDICT ([0006-provider-readiness-and-local-ecdict.md](0006-provider-readiness-and-local-ecdict.md)), while avoiding hardcoded upstream release URLs.
