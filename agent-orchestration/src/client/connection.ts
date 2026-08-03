import { Connection, Client } from "@temporalio/client";
import {
  loadTemporalRuntimeConfig,
  type TemporalRuntimeConfig,
} from "../runtime/config.js";

export async function createTemporalClient(
  env: NodeJS.ProcessEnv = process.env,
): Promise<{ client: Client; config: TemporalRuntimeConfig; connection: Connection }> {
  const config = loadTemporalRuntimeConfig(env);
  const connection = await Connection.connect({ address: config.address });
  const client = new Client({ connection, namespace: config.namespace });
  return { client, config, connection };
}
