# Use user-owned credentials for cloud translation

The first release integrates the official Google Cloud Translation Basic (v2) and Microsoft Azure Translator APIs. Users supply their own credentials, and the desktop client calls the selected backend directly. This lets the desktop app ship independently and associates usage and billing with the user's cloud resources.

Each translation calls one backend, uses automatic source-language detection, and starts with the last selected target language. Changing the backend or target language in the popup translates the same source text with the new selection.

## First run

The user chooses a backend, enters credentials, and confirms the target language. Suggest the system language if the selected backend supports it and English otherwise. One configured backend is enough to begin translating. The user binds the global shortcut through the desktop.

## Storage and failures

Persist credentials through the system keyring. When the keyring is unavailable, users can enter credentials for the current session and keep them in memory until quit. Store ordinary preferences separately. Keep the current source text and translated text in memory. Diagnostics may include timing and error categories and omit credentials and translation content.

On failure, retain the source text and distinguish credential errors, rate limits, timeouts, and text-length errors. Retrying or changing the backend requires user action, so a failure cannot send text to another backend or trigger an additional request by itself.
