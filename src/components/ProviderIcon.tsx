import type { Provider } from "../inventory";
import codexIcon from "../assets/codex.svg";
import antigravityIcon from "../assets/antigravity.svg";
import claudeIcon from "../assets/claude.svg";

export const providerIcons: Record<Provider, string> = {
  codex: codexIcon,
  antigravity: antigravityIcon,
  claude: claudeIcon,
};

export function ProviderIcon({
  provider,
  size = 15,
}: {
  provider: Provider;
  size?: number;
}) {
  return (
    <img
      src={providerIcons[provider]}
      alt=""
      width={size}
      height={size}
      class="provider-icon"
      aria-hidden="true"
    />
  );
}
