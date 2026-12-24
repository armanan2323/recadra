import { CircleCheck, CircleSlash, CircleX, RefreshCw } from "lucide-react";
import type { EncoderReport } from "../bindings/EncoderReport";
import type { VideoCodec } from "../bindings/VideoCodec";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { VIDEO_CODECS } from "../lib/encoding";
import { useApp } from "../state/app";
import { attempt } from "../state/notices";
import { Found, Group } from "./parts";

function EncoderRow({ report }: { report: EncoderReport }) {
  const Icon =
    report.state === "available" ? CircleCheck : report.state === "failed" ? CircleX : CircleSlash;
  return (
    <div className={`encoder encoder-${report.state}`}>
      <Icon size={15} aria-hidden />
      <div>
        <p>{report.name}</p>
        <p className="field-note">
          {report.state === "available"
            ? `Works. Encoded ${report.fps} frames per second at 1280 × 720 in the test.`
            : report.state === "failed"
              ? `Does not work here. ${report.reason}`
              : "Not part of the installed FFmpeg."}
        </p>
      </div>
      <span className="encoder-kind">{report.hardware ? "Hardware" : "Software"}</span>
    </div>
  );
}

export function EncodersPage() {
  const { testing, reports } = useApp((a) => a.encoders);
  return (
    <>
      <Found words="test encoders hardware nvenc quick sync amf">
        <p className="form-note">
          Rift Studio offers an encoder only after it has encoded a short clip on this computer.
          Another graphics card or a new driver can change the result.
        </p>
        <Button
          icon={RefreshCw}
          disabled={testing}
          onClick={() => void attempt(commands.retestEncoders())}
        >
          {testing ? "Testing" : "Test again"}
        </Button>
      </Found>
      {(Object.keys(VIDEO_CODECS) as VideoCodec[]).map((codec) => (
        <Group key={codec} title={VIDEO_CODECS[codec]}>
          {reports
            .filter((r) => r.codec === codec)
            .map((report) => (
              <Found key={report.id} words={`${report.name} ${report.id} encoder ${report.family}`}>
                <EncoderRow report={report} />
              </Found>
            ))}
        </Group>
      ))}
    </>
  );
}
