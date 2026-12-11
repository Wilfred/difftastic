// A short document with markup, math, and code.
#set heading(numbering: "1")
#let greet(name) = [
  Hello, *#name*!
]

= Introduction <intro>
This is _Typst_ with a link to #link("https://typst.app")[typst].

- First item
- Second item

See @intro and $ x^2 + y^2 = z^2 $.
#greet("world")
#if true [A sentence.] else [Another sentence.]

```rust
let value = 1;
```
