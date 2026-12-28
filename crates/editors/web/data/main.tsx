import { kept } from "../frame"
import "../slides/base.css"
import { parts } from "../slides/connect-parts"
import { data } from "./data.js"
import "./data.css"

parts(data, "data", await kept())
