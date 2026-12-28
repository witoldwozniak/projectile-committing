import { kept } from "../frame"
import "./base.css"
import { text } from "./connect"
import { slides } from "./slides.js"
import "./slides.css"

text(slides, "slides", await kept())
