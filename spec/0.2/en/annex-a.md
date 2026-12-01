## Annex A (informative) Limits

The limits set throughout the text, gathered for implementers. Where this annex and the text differ, the text prevails.

### A.1 Sizes a tool must be able to read

For the files that general tools parse, this standard sets only how large a file a tool must at least be able to read; larger ones may be refused. When sealing, a tool warns of a file larger than the size given here (7.1). This standard sets no limit on the size of the other files of an object (3.1).

| File | A tool must be able to read at least | Section |
|---|---|---|
| A manifest, a type file, `history.json`, `library.yaml`, a note, the source list beside an object, a removal record | 1 MiB each | 3.2.3, 3.5, 3.4, 6.1, 4.1, chapter 4 |
| A volume of a library list | 16 MiB | 5.2 |

### A.2 Limits on names and syntax

| What | Limit | Section |
|---|---|---|
| Prefix of an object name | 2 to 8 characters; 3 for the types this standard defines | 2.1, chapter 9 |
| Hash in an object name | exactly 40 hexadecimal digits; 64 reserved | 2.1 |
| A name of a file or directory, object names and draft names included | 1 to 64 characters | 3.1, 2.4 |
| Nesting in a manifest or type file | 16 levels | 3.2.3 |
| A mapping key in a manifest or type file | 1024 characters as written, including quotes | 3.2.3 |
| An integer in a manifest or type file | 18 digits | 3.2.3 |

Other lengths, counts and levels, such as the lengths of the fields of a source list, the levels of include, or how many sources are tried for each object, this standard does not set; they are for tools.

### A.3 Recommendations

| What | Recommended at most | Section |
|---|---|---|
| The path of any file in a library | 190 characters | 6.2 |
