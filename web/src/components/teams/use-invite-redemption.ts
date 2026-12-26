import { useCallback, useRef, useState } from "react";
import type { ApiProblemError } from "@/api/problem";
import type { components } from "@/api/schema";
import { asProblem, unwrap } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";

type InvitePreview = components["schemas"]["InvitePreview"];
type TeamMembership = components["schemas"]["TeamMembership"];

export type InviteRedemptionPhase = "idle" | "inspecting" | "ready" | "joining";

export interface InviteRedemption {
  phase: InviteRedemptionPhase;
  preview: InvitePreview | null;
  problem: ApiProblemError | null;
  inspect: (code: string) => Promise<void>;
  join: () => Promise<TeamMembership | null>;
  reset: () => void;
}

export function useInviteRedemption(): InviteRedemption {
  const { apiClient } = useAuth();
  const [phase, setPhase] = useState<InviteRedemptionPhase>("idle");
  const [preview, setPreview] = useState<InvitePreview | null>(null);
  const [problem, setProblem] = useState<ApiProblemError | null>(null);
  const codeRef = useRef<string | null>(null);
  const inspectingRef = useRef<string | null>(null);
  const readyRef = useRef<string | null>(null);
  const runRef = useRef(0);

  const reset = useCallback((): void => {
    runRef.current += 1;
    codeRef.current = null;
    inspectingRef.current = null;
    readyRef.current = null;
    setPhase("idle");
    setPreview(null);
    setProblem(null);
  }, []);

  const inspect = useCallback(
    async (rawCode: string): Promise<void> => {
      const code = rawCode.trim();
      if (code.length === 0) {
        return;
      }
      if (inspectingRef.current === code || readyRef.current === code) {
        return;
      }
      const run = runRef.current + 1;
      runRef.current = run;
      inspectingRef.current = code;
      codeRef.current = code;
      readyRef.current = null;
      setPhase("inspecting");
      setPreview(null);
      setProblem(null);
      try {
        const data = unwrap(await apiClient.POST("/api/v1/invites/inspect", { body: { code } }));
        if (run !== runRef.current) {
          return;
        }
        inspectingRef.current = null;
        readyRef.current = code;
        setPreview(data);
        setPhase("ready");
      } catch (caught) {
        if (run !== runRef.current) {
          return;
        }
        inspectingRef.current = null;
        codeRef.current = null;
        setProblem(asProblem(caught));
        setPhase("idle");
      }
    },
    [apiClient],
  );

  const join = useCallback(async (): Promise<TeamMembership | null> => {
    const code = codeRef.current;
    if (code === null) {
      return null;
    }
    const run = runRef.current;
    setPhase("joining");
    setProblem(null);
    try {
      const joined = unwrap(await apiClient.POST("/api/v1/invites/redeem", { body: { code } }));
      if (run !== runRef.current) {
        return null;
      }
      return joined;
    } catch (caught) {
      if (run !== runRef.current) {
        return null;
      }
      setProblem(asProblem(caught));
      setPhase("ready");
      return null;
    }
  }, [apiClient]);

  return { phase, preview, problem, inspect, join, reset };
}
