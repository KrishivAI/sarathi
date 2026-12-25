// SPDX-License-Identifier: Apache-2.0

/** How a turn ended. */
export type Outcome = "finished" | "ran_out" | "interrupted" | "refused" | "failed" | "unknown";

/** Tokens of a model call. */
export interface Usage {
  input_tokens: number;
  output_tokens: number;
  cache_creation_input_tokens: number;
  cache_read_input_tokens: number;
}

/** What a block of a message is. */
export type BlockKind =
  | { type: "text" | "thinking" | "redacted_thinking" | "server_tool_result" | "compaction" }
  | { type: "tool_use"; id: string; name: string; input: { start: number; end: number } }
  | { type: "server_tool_use"; id: string; name: string }
  | { type: "opaque"; block_type: string };

/** A message of the model, without its text: the ranges are places in the log. */
export interface MessageView {
  id: string | null;
  model: string | null;
  stop_reason: string | null;
  stop_details: unknown;
  usage: Usage;
  blocks: { kind: BlockKind; range: { start: number; end: number } }[];
}

/**
 * What happens in a turn, in the words of the session's log. A later version can add types: ignore the ones you do
 * not know.
 */
export type Event =
  | { type: "turn_started"; turn: number }
  | { type: "model_call"; seq: number; provider: string; model: string }
  | { type: "delta"; block: number; kind: "text" | "thinking" | "input_json" | "unknown"; text: string }
  | { type: "assistant_message"; seq: number; view: MessageView }
  | { type: "permission_asked"; call: string; tool: string; input: unknown; subject?: string }
  | { type: "tool_started"; call: string; tool: string }
  | { type: "tool_finished"; call: string; is_error: boolean; preview: string }
  | {
      type: "segment_started";
      segment: number;
      reason: "compaction" | "protocol_switch" | "fork" | "unknown";
    }
  | { type: "usage"; seq: number; usage: Usage; cost_micros: number | null }
  | { type: "error"; kind: string; detail: string }
  | { type: "done"; turn: number; outcome: Outcome };
