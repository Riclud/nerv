import { lazyGlobals } from "nerv:internal/globals"

// fetch is compiled on first use, so a script without network pays nothing for it.
lazyGlobals("nerv:internal/fetch", ["fetch", "Headers", "Response"])

lazyGlobals("nerv:internal/performance", ["performance"])
