// A short document with markup, math, and code.
#set heading(numbering: "1")
#let greet(name) = [Hello, *#name*!]

= Introduction <intro>
This is _Typst_ with a link to #link("https://typst.app", [Typst]).

- First item
- A new item
- Second item

See @overview and $ x^2 + y^2 = r^2 $.
#greet("reader")
#if false [A sentence.] else [Another sentence.]

#figure(
  ```rust
  let value = 2;
  ```,
) <overview>
