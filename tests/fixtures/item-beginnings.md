# What an item may begin with (TDD 2.4f)

Every marker must stand on the first line of its own item, never alone on a line above it.

- A plain item, for reference.
- > An item that begins with a quote.
- > > And one with a quote in a quote.
- > 1. A list in a quote.
- - A list in a list, both bullets on one line.
  - Its second item.
- 1. A number in a bullet.
- # A heading
- ### A smaller heading
- ```rust
  fn first() {}
  fn second() {}
  ```
- | Fruit | Count |
  |-------|-------|
  | Plum  | 12    |
- ![A missing picture](missing.png)
- <details>
  <summary>A closed section</summary>

  Its hidden text.

  </details>
- A plain item to end with.

1. > A numbered quote.
2. - A bullet in a number.
3. ## A numbered heading
4. ```
   numbered code
   ```
5. A plain number.

- [ ] A plain task.
  - > A quote under a task.

After the lists.
