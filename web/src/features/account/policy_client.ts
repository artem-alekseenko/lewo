import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
export type AccessState = "eligible" | "consent_required" | "subscription_required" | "policy_unavailable";
export type PolicyDocument = { purpose: "terms" | "privacy"; version: string; digest: string; locale: string; source: string; required: true };
export type PolicyState = { state: AccessState; emailVerified: boolean; documents: PolicyDocument[]; adultConfirmed: boolean; analytics: boolean; marketing: boolean };
export function parsePolicy(value: unknown): PolicyState {
  if (!value || typeof value !== "object") throw new Error("policy_unavailable");
  const s = value as PolicyState;
  if (!["eligible","consent_required","subscription_required","policy_unavailable"].includes(s.state)
    || [s.emailVerified,s.adultConfirmed,s.analytics,s.marketing].some(v=>typeof v!=="boolean")
    || !Array.isArray(s.documents) || s.documents.length>2) throw new Error("policy_unavailable");
  const purposes = new Set<string>();
  for (const d of s.documents) {
    if (!d || !["terms","privacy"].includes(d.purpose) || purposes.has(d.purpose)
      || typeof d.version!=="string" || d.version.length<1 || d.version.length>128
      || typeof d.digest!=="string" || !/^[a-f0-9]{64}$/.test(d.digest)
      || typeof d.locale!=="string" || d.locale.length<2 || d.locale.length>35
      || typeof d.source!=="string" || d.source.length>512 || !/^https:\/\/lewo\.app\/legal\/[a-zA-Z0-9/_.-]+$/.test(d.source)
      || d.required!==true) throw new Error("policy_unavailable");
    purposes.add(d.purpose);
  }
  if (s.state==="eligible" && (!s.emailVerified || !s.adultConfirmed || purposes.size!==2)) throw new Error("policy_unavailable");
  return s;
}
export class PolicyClient {
  constructor(private readonly tokens: AuthTokenProvider, private readonly transport: typeof fetch = fetch) {}
  async request(action: "sync" | "accept" | "choices" | "withdraw", body?: object): Promise<PolicyState> {
    const token = await this.tokens.getValidIdToken();
    const response = await this.transport(`/api/v1/account-policy/${action}`, {
      method:"POST", cache:"no-store", credentials:"same-origin",
      headers:{ Authorization:`Bearer ${token}`, "Content-Type":"application/json" },
      ...(body===undefined ? {} : {body:JSON.stringify(body)}),
    });
    if (!response.ok) throw new Error("policy_unavailable");
    const text = await response.text();
    if (text.length>16_384) throw new Error("policy_unavailable");
    return parsePolicy(JSON.parse(text));
  }
}
