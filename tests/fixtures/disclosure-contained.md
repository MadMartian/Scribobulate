# Closed sections inside quotes and lists

Every section here is closed on arrival. Its line shows its label, then the opening of what
it hides. The word `quince` is in each body and nowhere else but this paragraph.

## At top level

<details>
<summary>Top level</summary>

Plain body with *one* quince.

</details>

## In a quote

> A lead-in line.
>
> <details>
> <summary>Quoted</summary>
>
> Quoted body with *one* quince.
>
> </details>

## In a quote inside a quote

> > <details>
> > <summary>Quoted twice</summary>
> >
> > Deeper body with one quince
> and a lazy line that drops a marker.
> >
> > </details>

## In a list item

100. <details>
     <summary>Listed</summary>

     Listed body with *one* quince.

     </details>

## In a quote inside a list item

- > <details>
  > <summary>Quoted in a list</summary>
  >
  > List and quote body with one quince.
  >
  > </details>

## A quote and code of its own

> <details>
> <summary>Markers of its own</summary>
>
> > An inner quote with one quince.
>
> ```
> > a code line
> ```
>
> </details>

## With no blank lines

> <details><summary>Compact</summary>
> first line with one quince
> and the last line
> </details>

## The end

Nothing is hidden below this line.
