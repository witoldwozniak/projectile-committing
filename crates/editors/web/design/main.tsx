import { kept } from "../frame"
import "../slides/base.css"
import { text } from "../slides/connect"
import "../slides/slides.css"
import "./design.css"
import { design } from "./design.js"

text(design, "design", await kept())
