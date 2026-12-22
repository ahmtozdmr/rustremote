import logoUrl from "../assets/logo.svg";

/** RustRemote mark: terminal prompt + signal arcs on its own dark tile (readable in every theme). */
export default function Logo({ size = 20, className = "" }: { size?: number; className?: string }) {
  return <img src={logoUrl} width={size} height={size} alt="RustRemote" className={`shrink-0 select-none ${className}`} draggable={false} />;
}
