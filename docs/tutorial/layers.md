# Layers

Some PDFs keep part of their content in **layers** (the standard calls them
optional content): plans with one layer per floor, maps with roads and labels
apart, forms with a layer of instructions that doesn't print. A viewer lets you
show or hide each one.

```python
import ozaru

for layer in ozaru.layers("plan.pdf"):
    print(layer.name, "shown" if layer.visible else "hidden")
```

| Attribute | What it is |
|---|---|
| `name` | The name a viewer shows. Several layers can share one. |
| `visible` | Whether the PDF opens with it shown. |
| `locked` | Whether the PDF asks viewers not to let it be switched. |
| `intents` | What it is for: `View`, `Design`, or both. |

## What a hidden layer has

ozaru reads a PDF as a viewer shows it: the text, images and drawings of a
hidden layer aren't extracted, searched or drawn, in `extract_text`, `search`,
`extract_images`, `render_page` and the rest. To find text in hidden layers too,
search with `hidden=True`:

```python
ozaru.search("plan.pdf", "draft", hidden=True)
```

!!! note "Redacting reaches every layer"
    `redact` and `redact_text` remove what is in the area or the text, in every
    layer, hidden or not: what a viewer can show again must go too.

## Show and hide layers

`set_layers` saves the PDF so that it opens with the layers you name shown or
hidden, in any viewer and in ozaru:

```python
ozaru.set_layers("plan.pdf", "ground-floor.pdf", show="Ground floor", hide=["First floor", "Notes"])
```

Every layer with a name you give changes; a name the PDF doesn't have raises
`ValueError`. With `incremental=True`, the change is added at the end of the
file, which keeps its signatures valid.

To read what a hidden layer has, show it first, then extract:

```python
ozaru.set_layers("plan.pdf", "all.pdf", show=[layer.name for layer in ozaru.layers("plan.pdf")])
text = ozaru.extract_text("all.pdf")
```

## From the command line

```console
$ ozaru layers plan.pdf
shown	Ground floor
hidden	First floor
$ ozaru layers plan.pdf --show "First floor" --hide "Ground floor" -o first.pdf
first.pdf
```
