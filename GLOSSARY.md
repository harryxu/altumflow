# Altumflow

Altumflow is a desktop tool for translating text selected in other applications.

## Language

**Selection translation**  
A translation initiated with a global shortcut after selecting text in another application.

**Source text**  
The text the user submits to Altumflow for translation.

**Source language**  
The language of the **source text**, which may be chosen explicitly or left unset for automatic detection.

**Target language**  
The language the user wants the **source text** translated into.

**Language pair**  
A directed combination of a **source language** and a **target language** (`source → target`).

**Translated text**  
The result of translating the **source text** into the **target language**.

**Translation popup**  
The floating window opened by the global shortcut. It shows the **source text** above the **translated text**.

**Translation provider**  
A named translation service or local dictionary shown in Altumflow with its own identity, icon, enablement state, and settings.

**Translation backend**  
A service or data source that provides a translation for the **source text**.

**Translation workflow**  
The platform-independent progression from receiving or editing **source text** and choosing languages, to dispatching requests across **translation providers** and resolving the current **translated text** or errors.
