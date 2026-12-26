import { X } from "lucide-react";
import type { JobInfo } from "../bindings/JobInfo";
import type { JobKind } from "../bindings/JobKind";
import * as commands from "../bindings/commands";
import { percent } from "../lib/format";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";
import { IconButton } from "./Button";

const TEXTS: Record<JobKind, string> = {
  convert: "Converting to MP4",
  repair: "Repairing",
  clip: "Creating a clip",
};

function Job({ job }: { job: JobInfo }) {
  const progress = job.state.state === "running" ? job.state.progress : 1;
  const text = TEXTS[job.kind];
  return (
    <div className="job">
      <span>
        {text}
        {progress !== null && ` ${percent(progress * 100)}`}
      </span>
      <progress max={1} value={progress ?? undefined} aria-label={text} />
      <IconButton
        icon={X}
        size={14}
        label="Cancel"
        onClick={() => void attempt(commands.cancelJob(job.id))}
      />
    </div>
  );
}

/** Work in the background on one recording, or on all of them. */
export function Jobs({ recording }: { recording?: string }) {
  const jobs = useStatus((s) => s?.jobs);
  return jobs
    ?.filter((job) => recording === undefined || job.recording === recording)
    .map((job) => <Job key={job.id} job={job} />);
}
