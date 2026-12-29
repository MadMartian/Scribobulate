---
title: Where comments go
---

# Comment places

## A heading above a comment

{>>C1: between the heading and the list<<}

- first item
- second item

{>>C2: after the list, before the paragraph<<}

A paragraph with a comment {>>C3: before the backslash break<<}\
and its second line.

{>>C4: opens the paragraph below it<<}
The paragraph it introduces.

## A heading {>>C5: in the heading's own line<<}

1. one
2. two

{>>C6: between two and three<<}

3. three

   {>>C7: inside item three<<}

> A quote.
>
> {>>C8: inside the quote<<}

{>>C9: after the quote<<}

```
code
```

{>>C10: after the code<<}

| Column | Other |
|---|---|
| cell {>>C11: in the first cell<<} | cell |

{>>C12: after the table<<}

{>>C13: directly after C12<<}

<details>
<summary>Section</summary>

{>>C14: first in the section<<}

The section's text.

</details>

***

Some **bold {>>C15: inside the bold<<} text** and the end.

{>>C16: last in the document<<}
