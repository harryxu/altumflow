# Separate desktop integration from translation

Keep platform-specific shortcut registration, selection capture, and window behavior outside the translation workflow. The workflow owns request state and invokes a translation backend through a platform-independent interface. That interface accepts plain source text and a target language and returns translated text with an optional detected source language. This lets a future platform reuse the workflow and lets backends evolve independently of the UI.

Register the two built-in backends in the application. The internal interface can later host an adapter for third-party backends once the extension model is chosen. Richer operations such as dictionary lookup can use distinct interfaces when their result shapes are understood.

Use a native desktop UI. Implement the Linux desktop integrations in the first release and keep future Windows and macOS integrations outside the shared workflow.
