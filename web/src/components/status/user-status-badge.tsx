import { useTranslation } from "react-i18next";
import type { components } from "@/api/schema";
import { StatusBadge, type StatusState } from "@/components/status/status-badge";

type UserStatus = components["schemas"]["UserStatus"];

const STATES: Record<UserStatus, StatusState> = {
  active: "ok",
  pending: "idle",
  disabled: "idle",
};

export function UserStatusBadge({
  status,
  className,
}: {
  status: UserStatus;
  className?: string;
}): React.JSX.Element {
  const { t } = useTranslation();
  return <StatusBadge state={STATES[status]} label={t(`status.${status}`)} className={className} />;
}
