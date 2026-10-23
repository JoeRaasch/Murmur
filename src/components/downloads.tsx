import { Fragment, type CSSProperties } from "react";
import type { Component } from "../lib/api";
import { isActive, isDone, progressOf, STATE_LABEL } from "../lib/components";

/** A file path that wraps after its separators rather than mid-word. */
export function PathText({ path }: { path: string }) {
  const parts = path.split(/(?<=[\\/])/);
  return (
    <>
      {parts.map((part, i) => (
        <Fragment key={i}>
          {part}
          {i < parts.length - 1 && <wbr />}
        </Fragment>
      ))}
    </>
  );
}

/** A thin bar. Its fill follows the download smoothly; checking and unpacking pulse instead. */
export function ProgressBar({ component }: { component: Component }) {
  const tone = isDone(component)
    ? "done"
    : component.state === "error"
      ? "error"
      : component.state === "verifying" || component.state === "extracting"
        ? "busy"
        : "active";
  return (
    <span className="progress" data-tone={tone} role="progressbar" aria-valuenow={Math.round(progressOf(component) * 100)} aria-valuemin={0} aria-valuemax={100}>
      <span className="progress-fill" style={{ "--p": progressOf(component) } as CSSProperties} />
    </span>
  );
}

/** Installed, Update available, Not installed, Downloading 42%, Waiting, Checking 40%, Unpacking or Failed. */
export function ComponentChip({ component }: { component: Component }) {
  const { state } = component;
  const done = isDone(component) && state !== "error";
  const dot = state === "outdated" ? "starting" : done ? "ready" : state === "error" ? "error" : isActive(state) ? "starting" : "idle";
  const label =
    state === "outdated"
      ? STATE_LABEL.outdated
      : done
        ? STATE_LABEL.installed
        : state === "downloading" || (state === "verifying" && component.receivedBytes > 0)
          ? `${STATE_LABEL[state]} ${Math.floor(progressOf(component) * 100)}%`
          : STATE_LABEL[state];
  return (
    <span className="chip component-chip tabular" title={component.error ?? undefined}>
      <span className="dot" data-state={dot} />
      {label}
    </span>
  );
}
