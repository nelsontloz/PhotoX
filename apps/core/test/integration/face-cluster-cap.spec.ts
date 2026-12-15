import { JwtService } from '@nestjs/jwt';
import { FACE_EMBEDDING_DIM } from '@photox/shared-types';
import { CoreClient } from '../../../worker-service/src/core/core-client.service';
import {
  closeTestApp,
  createApiTestApp,
  jobSig,
  resetDb,
  seedAsset,
  seedFile,
  seedUser,
} from './helpers';
import type { ApiTestApp } from './helpers';
import { TEST_WORKER_SECRET } from './test-setup';

// Core's applyClusters hard limit (apps/core/src/persons/persons.service.ts) — the worker's
// default cluster walk must not hand it a larger single plan.
const FACE_COUNT = 5001;

describe('face clustering batch cap (worker walk vs core apply limit)', () => {
  let t: ApiTestApp;
  let prevCoreUrl: string | undefined;

  beforeAll(async () => {
    t = await createApiTestApp();
    prevCoreUrl = process.env.CORE_URL;
    await t.app.listen(0);
    const httpServer = t.app.getHttpServer() as {
      address(): { port: number } | string | null;
    };
    const address = httpServer.address();
    const port = typeof address === 'object' && address !== null ? address.port : 0;
    process.env.CORE_URL = `http://127.0.0.1:${port}`;
  }, 120_000);

  afterAll(async () => {
    if (prevCoreUrl === undefined) delete process.env.CORE_URL;
    else process.env.CORE_URL = prevCoreUrl;
    await closeTestApp(t);
  });

  beforeEach(async () => {
    await resetDb(t);
  });

  it(
    'accepts the default worker walk as one applyClusters plan',
    async () => {
      const user = await seedUser(t);
      const file = await seedFile(t, user.id);
      const asset = await seedAsset(t, user.id, file.id);
      const embedding = JSON.stringify(
        Array.from({ length: FACE_EMBEDDING_DIM }, () => 0.1),
      );
      await t.dataSource.query(
        `INSERT INTO faces (id, "assetId", "userId", box, confidence, embedding)
         SELECT gen_random_uuid(), $1, $2, '{"x":0,"y":0,"w":10,"h":10}'::jsonb, 0.9, $3
         FROM generate_series(1, $4::int)`,
        [asset.id, user.id, embedding, FACE_COUNT],
      );

      const client = new CoreClient(new JwtService({ secret: TEST_WORKER_SECRET }));
      const binding = { sig: jobSig(user.id, user.id) };
      const walk = await client.getFacesForCluster(user.id, binding);
      const faceIds = walk.unassigned.map((face) => face.id);

      expect(faceIds.length).toBeGreaterThan(0);
      // Reproduces the 10_000-cap vs 5_000-limit mismatch: FaceClusterService submits the
      // walk's unassigned set as one applyClusters call, which core 400s above 5000 faces.
      const result = await client.applyClusters(
        user.id,
        {
          creates: [
            {
              clusterLabel: 'cluster-cap-test',
              faceIds,
              coverFaceId: faceIds[0]!,
            },
          ],
          attaches: [],
        },
        binding,
      );
      expect(result.assigned).toBe(faceIds.length);
    },
    60_000,
  );
});
