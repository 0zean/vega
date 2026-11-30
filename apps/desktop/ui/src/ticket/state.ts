// The review ticket's states. An order can be submitted only from
// `reviewed`, holding the id the shell's review returned; any change to
// the limit goes back to `draft` and drops that id.

import type { OrderStatusView, TicketView } from "../bindings";

export type TicketState =
  | { step: "pricing"; limit: string }
  | { step: "draft"; limit: string; ticket: TicketView }
  | { step: "reviewed"; limit: string; ticket: TicketView; reviewId: string }
  | { step: "submitting"; limit: string; ticket: TicketView; reviewId: string }
  | {
      step: "submitted";
      limit: string;
      ticket: TicketView;
      brokerId: string;
      status: OrderStatusView | null;
    };

export type TicketAction =
  | { kind: "priced"; ticket: TicketView }
  | { kind: "limit"; limit: string }
  | { kind: "reviewed"; ticket: TicketView; reviewId: string }
  | { kind: "submit" }
  | { kind: "submitted"; brokerId: string }
  | { kind: "submitFailed" }
  | { kind: "status"; status: OrderStatusView };

export const INITIAL: TicketState = { step: "pricing", limit: "" };

/** True only in the one state from which an order may be sent. */
export function canSubmit(state: TicketState): state is Extract<TicketState, { step: "reviewed" }> {
  return state.step === "reviewed";
}

export function reduce(state: TicketState, action: TicketAction): TicketState {
  switch (action.kind) {
    case "priced":
      // Prices arriving after review change nothing: review fixed them.
      if (state.step === "pricing") {
        return { step: "draft", limit: state.limit || action.ticket.limit, ticket: action.ticket };
      }
      return state.step === "draft" ? { ...state, ticket: action.ticket } : state;
    case "limit":
      if (state.step === "submitting" || state.step === "submitted") return state;
      return state.step === "pricing"
        ? { step: "pricing", limit: action.limit }
        : { step: "draft", limit: action.limit, ticket: state.ticket };
    case "reviewed":
      if (state.step !== "draft") return state;
      return { ...state, step: "reviewed", ticket: action.ticket, reviewId: action.reviewId };
    case "submit":
      return canSubmit(state) ? { ...state, step: "submitting" } : state;
    case "submitted":
      if (state.step !== "submitting") return state;
      return {
        step: "submitted",
        limit: state.limit,
        ticket: state.ticket,
        brokerId: action.brokerId,
        status: null,
      };
    case "submitFailed":
      return state.step === "submitting" ? { ...state, step: "reviewed" } : state;
    case "status":
      return state.step === "submitted" && state.brokerId === action.status.brokerId
        ? { ...state, status: action.status }
        : state;
  }
}
