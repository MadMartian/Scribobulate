# Quotes in lists (TDD 2.11c)

Each bar must stand beside its own quoted text, right of the bullet or number of the item
the quote is in. The panel of a theme that draws one starts at that quote's outermost bar.

> A quote in no list, for reference: its bar stands at the page's text margin.

- An item, then a quote long enough to wrap at any usual window width.

  > The quoted words of the first item go on for long enough that they reach the right
  > edge of the page and wrap, and every wrapped line stands beside the same bar.

  - A nested item.

    > Quoted one level deeper.

- > An item that begins with its quote.

1. A numbered item.

   > - A list in the quote in the item.
   > - [ ] And a task.
   >
   > 100. And a number.

> A quote around a list.
>
> - An item in it.
>
>   > A quote in that item: two bars, each beside its own text.
>
> The outer quote again.

- What a quote in an item may hold.

  > ```rust
  > fn quoted() {}
  > ```
  >
  > | Fruit | Count |
  > |-------|-------|
  > | Plum  | 12    |
  >
  > ![A missing picture](missing.png)
  >
  > <details>
  > <summary>A closed section</summary>
  >
  > Its text, quoted too.
  >
  > </details>
