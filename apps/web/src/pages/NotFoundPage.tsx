import { Compass } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";

import { AuraDeskLogo } from "../components/AuraDeskLogo";
import { Button, EmptyState } from "../components/ui";

/**
 * The page behind an unknown URL.
 *
 * Before this existed the router redirected every unmatched path to the
 * dashboard, which made a mistyped or outdated link look like the app had
 * simply ignored the request.
 */
export function NotFoundPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();

  return (
    <div className="aura-bg flex min-h-screen flex-col items-center justify-center gap-8 px-6 text-center">
      <AuraDeskLogo size={48} />
      <EmptyState
        icon={<Compass className="aura-icon-lg" aria-hidden="true" />}
        title={t("notFound.title")}
        description={t("notFound.description")}
        action={
          <Button variant="primary" onClick={() => navigate("/")}>
            {t("notFound.action")}
          </Button>
        }
        className="max-w-md"
      />
    </div>
  );
}
