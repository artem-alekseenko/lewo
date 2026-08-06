import { Connection, Client } from "@temporalio/client";
import {
  buildClientConnectionConnectOptions,
  loadTemporalConnectionConfig,
  type TemporalConnectionConfig,
} from "../runtime/temporal-connection.js";

/**
 * Shared operator/client Temporal connection (TA013.1).
 * Uses the same mTLS/security boundary as Worker connections.
 */
export async function createTemporalClient(
  env: NodeJS.ProcessEnv = process.env,
): Promise<{
  client: Client;
  config: TemporalConnectionConfig;
  connection: Connection;
}> {
  const config = loadTemporalConnectionConfig(env);
  const connection = await Connection.connect(
    buildClientConnectionConnectOptions(config),
  );
  const client = new Client({ connection, namespace: config.namespace });
  return { client, config, connection };
}
