# A document that ends in a disclosure

The last block below closes the document: nothing follows it, not even a blank line that
draws anything. Folding it must not redraw the page (TDD 2.26i).

## Filler

Alpha bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike november
oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu.

Alpha bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike november
oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu.

Alpha bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike november
oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu.

## Inside a list, with an item after it

- first item
- <details>
  <summary>Disclosure followed by another item</summary>

  A body inside the item, long enough to run past the collapsed preview's limit and wrap.

  </details>
- last item

## The end

<details open>
<summary>Outer, the last block</summary>

The outer body, long enough to run past the collapsed preview's limit so that opening and
closing it changes the text a great deal.

- a list
- of two items

| Column | Value |
|---|---|
| one | 1 |
| two | 2 |

<details>
<summary>Inner, also the last block</summary>

```rust
fn last() -> u32 {
    42
}
```

</details>

</details>
