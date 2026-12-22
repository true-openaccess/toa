# TOA library format standard, version 0.3

TOA (true open access) is a format standard for design libraries. Objects and the relations between them are written in plain files: naming an object gives the same value as git's tree hash, but needs no git. Version `0.3` publishes and shares objects through git repositories, so the same library works online and offline, in public and in private. Every object is named by the hash of its content, so a name always stands for the same content. This document is the standard of version `0.3`.

- The English text is normative. The Chinese version, `toa-0.3.zh.md`, is a translation; where the two differ, the English text prevails. The English terms are the only normative terminology; each translation keeps its own glossary. Annex B lists the differences from earlier versions.
- Chapters 12 to 20, the type specifications of the nine types, and Annex D, the simulator bindings, are part of this standard.
- The test vectors in `vectors/` are informative. Where they and this text differ, this text prevails (1.6).
- The core of the manifest is frozen from version `0.2` on: later versions only add to it and change nothing in it (chapter 10). All valid objects of version `0.2` remain valid in version `0.3`. The other parts make no promise of compatibility between versions `0.x`. Version `0.3` is not compatible with version `0.1`.
- Any tool, website or EDA integration may implement this standard. A reference tool, `toa`, is published with it.
