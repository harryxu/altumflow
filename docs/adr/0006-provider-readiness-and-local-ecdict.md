# Decouple backend enablement from readiness and add local ECDICT

Translation backends can be enabled or disabled independently of whether their prerequisites (such as a Google Cloud API key or a downloaded local dictionary database) are satisfied. When an enabled backend is invoked while unconfigured, `TranslationBackend::translate` returns a structured configuration error so the translation popup displays the error alongside a Settings action that opens the settings window directly to that backend's panel.

We also add a local English-to-Chinese dictionary backend powered by `skywind3000/ECDICT`, storing `stardict.db` under `$XDG_DATA_HOME/altumflow/ecdict/stardict.db` and querying it in-process with `rusqlite` (`bundled`) after extracting `ecdict-sqlite-28.zip` with `zip`.

## Consequences

- Revises [0002-user-owned-translation-credentials.md](0002-user-owned-translation-credentials.md): users can enable an unconfigured backend and discover missing prerequisites from the popup when translating.
- Bundling SQLite avoids runtime library mismatches across Linux distributions when shipping a single Arch Linux package.
