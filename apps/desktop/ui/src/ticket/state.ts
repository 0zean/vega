// The review ticket's states. An order can be submitted only from
// `reviewed`, holding the id the shell's review returned; any change to
// the limit goes back to `draft` and drops that id.
//
// One review, one order (M7-04): while a review is in flight the limit
// cannot change, and a review's reply is applied only if the limit on
// screen is the one it reviewed. A submission the broker never clearly
// answered leaves the ticket `unresolved` until the broker has been asked.

import type { OrderStatusView, TicketView } from "../bindings";

export type TicketState =
  | { step: "pricing"; limit: string }
  | { step: "draft"; limit: string; ticket: TicketView }
  | { step: "reviewing"; limit: string; ticket: TicketView }
  | { step: "reviewed"; limit: string; ticket: TicketView; reviewId: string }
  | { step: "submitting"; limit: string; ticket: TicketView; reviewId: string }
  | { step: "unresolved"; limit: string; ticket: TicketView; reviewId: string }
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
  | { kind: "review" }
  /** `limit` is the limit the review was asked for. */
  | { kind: "reviewed"; limit: string; ticket: TicketView; reviewId: string }
  | { kind: "reviewFailed" }
  | { kind: "submit" }
  | { kind: "submitted"; brokerId: string }
  | { kind: "submitFailed" }
  /** The broker gave no clear answer: the order may or may not exist. */
  | { kind: "unanswered" }
  /** The broker was asked: it holds the order as `brokerId`, or holds none. */
  | { kind: "resolved"; brokerId: string | null }
  | { kind: "status"; status: OrderStatusView };

export const INITIAL: TicketState = { step: "pricing", limit: "" };

/** True only in the one state from which an order may be sent. */
export function canSubmit(state: TicketState): state is Extract<TicketState, { step: "reviewed" }> {
  return state.step === "reviewed";
}

/** True while the limit may be typed in. */
export function canEditLimit(state: TicketState): boolean {
  return state.step === "pricing" || state.step === "draft" || state.step === "reviewed";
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
      if (!canEditLimit(state)) return state;
      return state.step === "pricing"
        ? { step: "pricing", limit: action.limit }
        : { step: "draft", limit: action.limit, ticket: state.ticket };
    case "review":
      return state.step === "draft" ? { ...state, step: "reviewing" } : state;
    case "reviewed":
      // A reply for another limit than the one on screen reviewed a
      // different order: it is dropped, and with it its review id.
      if (state.step !== "draft" && state.step !== "reviewing") return state;
      if (state.limit !== action.limit) {
        return { step: "draft", limit: state.limit, ticket: state.ticket };
      }
      return {
        step: "reviewed",
        limit: state.limit,
        ticket: action.ticket,
        reviewId: action.reviewId,
      };
    case "reviewFailed":
      return state.step === "reviewing" ? { ...state, step: "draft" } : state;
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
    case "unanswered":
      return state.step === "submitting" ? { ...state, step: "unresolved" } : state;
    case "resolved":
      if (state.step !== "unresolved") return state;
      // Nothing was sent: that review is spent, so the order is a draft again.
      return action.brokerId === null
        ? { step: "draft", limit: state.limit, ticket: state.ticket }
        : {
            step: "submitted",
            limit: state.limit,
            ticket: state.ticket,
            brokerId: action.brokerId,
            status: null,
          };
    case "status":
      return state.step === "submitted" && state.brokerId === action.status.brokerId
        ? { ...state, status: action.status }
        : state;
  }
}
