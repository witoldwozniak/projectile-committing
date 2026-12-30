import type { Setup } from "../build"

export default {
  changes: {
    // A copied cell that is a text in Excel or Google Sheets, such as 007, a postcode or a phone number, became a number.
    "@univerjs/sheets-ui/lib/es/index.js": [
      [
        "const pattern = this._getMsoNumfmtForNode(cell);",
        `const isTextOfDigits = /^{"1":2,/.test(cell.dataset.sheetsValue ?? "") && !Number.isNaN(Number(cell.textContent));
        const pattern = isTextOfDigits ? "@" : this._getMsoNumfmtForNode(cell);`,
      ],
      ["cellRichStyle = cellTextAndRichText.cellRichStyle;", "cellRichStyle = cellTextAndRichText.cellRichStyle; if (isTextFormat(pattern)) numfmtPattern = pattern;"],
      ["cellValue.v = Number(cellValue.v);", "if (isTextFormat(value.numfmtPattern)) cellValue.t = CellValueType.STRING; else cellValue.v = Number(cellValue.v);"],
    ],
  },
} satisfies Setup
