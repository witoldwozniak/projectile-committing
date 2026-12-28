import { kept } from "../frame"
import "../slides/base.css"
import { parts } from "../slides/connect-parts"
import { builds } from "./builds.js"
import "./builds.css"

parts(builds, "builds", await kept())
