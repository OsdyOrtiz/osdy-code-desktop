#let draft = json("draft.json")
#let headings = "Nunito Sans"
#let margins = (x: 30mm, y: 25mm)
#let letter-art(path) = image(path, width: 8.5in, height: 11in, fit: "stretch")

// The Word text boxes are anchored to the cover paragraph, not to the paper edge.
#page(paper: "us-letter", margin: margins, background: letter-art("cover.jpg"))[
  #place(top + center, dy: 163.7mm)[
    #text(font: headings, size: 26pt, weight: "bold")[Manual de Usuario]
  ]
  #place(top + center, dy: 178.5mm)[
    #block(width: 155.9mm, align(center, text(font: headings, size: 24pt, draft.title)))
  ]
]

// Edges of the baked footer band, measured on the 150 dpi body art.
#let footer = place(top + left, dx: 88.73mm, dy: 260.27mm, block(
  width: 127.17mm, height: 8.81mm,
  align(center + horizon, text(
    font: "Carlito", size: 12pt, weight: "bold", fill: white,
    "MANUAL DE USUARIO " + str(draft.year) + " " + draft.title,
  )),
))
#set page(
  paper: "us-letter", margin: margins,
  background: letter-art("body.jpg"), foreground: footer,
)
#set text(font: "Carlito", size: 12pt, top-edge: 0.8em, bottom-edge: -0.2em)
#set par(leading: 0.158em, spacing: 8pt)

#let numbered-heading(it, size, number-size, color) = context block(
  above: 12pt, below: 8pt, sticky: true,
  text(font: headings, size: number-size, weight: "bold", fill: color,
    counter(heading).display(it.numbering),
  ) + h(6pt) + text(font: headings, size: size, weight: "bold", it.body),
)
#show heading.where(level: 1, numbering: "1.1"): it => numbered-heading(it, 16pt, 26pt, rgb("#D7282F"))
#show heading.where(level: 2, numbering: "1.1"): it => numbered-heading(it, 12pt, 12pt, rgb("#76777A"))

#outline(title: image("contents.jpeg", width: 80mm), depth: 1)
#if draft.processes.len() > 0 [
  #pagebreak()
  #image("intro.png", width: 80mm)
  #for process in draft.processes [
    #heading(level: 1, numbering: "1.1", text(process.title))
    #if process.description != "" [#par(text(process.description))]
    #for step in process.steps [
      #heading(level: 2, numbering: "1.1", text(step.instruction))
      #if step.notes != "" [#par(text(step.notes))]
      #if step.image != none [
        #align(center, image(step.image.path, width: calc.min(155.9mm, 200mm * step.image.aspect)))
      ]
    ]
  ]
]
