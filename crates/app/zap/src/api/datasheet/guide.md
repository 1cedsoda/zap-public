How a component is drafted from a datasheet

    /// What it is, in one sentence.
    component Ldo33(
      /// ds page 14: AP2112K-3.3TRG1
      part: PartId = PartId { manufacturer: "Diodes Incorporated", mpn: "AP2112K-3.3TRG1", datasheet: "https://..", source: Datasheet },
      /// ds page 1: SOT25
      package: Package = Sot23(5),
      /// ds page 2: Pin Number
      pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
      /// ds page 2: No Connection
      unconnected: PadId = 4,
    ) {
      provenance(source: "datasheet", id: "AP2112-3.3", url: "https://..", licence: "the maker's", fetched: 2026-12-28, hash: "sha256:..")
      port vin: Net is SupplyIn
      ..
      require(vin, voltage: <= 6.5V, level: abs_max, because: "ds page 3: Power Supply Voltage")
      require(vin, voltage: 2.5V .. 6V, because: "ds page 3: Supply Voltage")
      out i_q: Current = Range { min: 0A, nominal: 55µA, max: 80µA } because "ds page 8: Quiescent Current"
    }

- Every fact names its page as the PDF counts them, then a colon and words that stand on the very line it was read from, copied
  exactly. Of a table cell with several lines take words of the line with the number, such as its condition. Several places are
  joined with `; `: `ds page 1: Output Voltage Accuracy; ds page 8: Output Voltage`.
- `id` is the exact variant. Many datasheets have a table for each voltage or package: read the one of this variant.
- A typical value is no limit: `Range { nominal: 55µA }`. A maximum rating (`level: abs_max`) is not where the part works.
- Where the datasheet calls a pin otherwise, a line above `pads` says so: `/// pwr.vcc is V+, pwr.gnd is GND`.
- What the datasheet does not say is left out, never filled in from memory.
- Write lengths of a drawing as they stand there and let Zap compute: `z: 2.7mm + 1.1mm`.

Compare the draft with `check` (its `text` may be a draft you have not proposed), mend what it finds by reading the page again, then
propose the file.
