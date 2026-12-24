/** Two plates of one frame, pulled apart along a fault line. */
export function Logo({ size = 18 }: { size?: number }) {
  return (
    <svg className="logo" width={size} height={size} viewBox="236 284 552 456" aria-hidden>
      <path className="logo-near" d="M252 300 H596 L452 724 H252 Z" />
      <path className="logo-far" d="M668 300 H772 V724 H524 Z" />
    </svg>
  );
}
