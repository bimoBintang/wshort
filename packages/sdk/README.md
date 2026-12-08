# @wshort/sdk

Type-only SDK for WShort plugins. It provides TypeScript types and the
`wshort:api` module declaration so editors can check plugin code.

Per ADR-0017, this package is **types only**. Runtime implementation lives in
the host-provided `wshort:api` module; do not import runtime values from
`@wshort/sdk`.

```ts
import type { DocumentContext, ExecutionResult } from "@wshort/sdk";
import { word } from "wshort:api";

export async function onActivate(): Promise<void> {
  const ctx: DocumentContext = await word.context({ fields: ["cursor"] });
  void ctx;
}
```

The shapes here mirror the Rust domain wire contract (`camelCase` JSON). When
the contract changes, update this package in the same change as the Rust/domain
source of truth.
