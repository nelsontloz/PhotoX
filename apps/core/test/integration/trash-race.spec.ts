import type { EntityManager } from 'typeorm';
import { AssetsService } from '../../src/assets/assets.service';
import {
  closeTestApp,
  createApiTestApp,
  resetDb,
  seedAsset,
  seedFile,
  seedUser,
} from './helpers';
import type { ApiTestApp } from './helpers';

describe('trash delete races with restore', () => {
  let t: ApiTestApp;

  beforeAll(async () => {
    t = await createApiTestApp();
  }, 120_000);

  afterAll(async () => {
    await closeTestApp(t);
  });

  beforeEach(async () => {
    await resetDb(t);
  });

  async function seedTrashedOwner() {
    const user = await seedUser(t);
    const file = await seedFile(t, user.id);
    const asset = await seedAsset(t, user.id, file.id, { isTrashed: true });
    return { user, file, asset };
  }

  /**
   * Runs `action` with a concurrent restore landing after its trashed pre-check / id read but
   * before hardDelete's transaction begins. That is the exact window where the permanent delete
   * must re-check `isTrashed` under the delete transaction.
   */
  async function raceRestoreIntoDelete(
    assets: AssetsService,
    userId: string,
    assetId: string,
    action: () => Promise<void>,
  ): Promise<void> {
    const originalTransaction = t.dataSource.transaction.bind(t.dataSource) as (
      fn: (em: EntityManager) => Promise<unknown>,
    ) => Promise<unknown>;
    const txSpy = vi.spyOn(t.dataSource, 'transaction');
    txSpy.mockImplementationOnce((async (fn: (em: EntityManager) => Promise<unknown>) => {
      await assets.restore(userId, assetId);
      return originalTransaction(fn);
    }) as unknown as typeof t.dataSource.transaction);
    try {
      await action();
    } finally {
      txSpy.mockRestore();
    }
  }

  it('emptyTrash keeps an asset restored between the id read and the delete', async () => {
    const { user, asset } = await seedTrashedOwner();
    const assets = t.app.get(AssetsService);

    await raceRestoreIntoDelete(assets, user.id, asset.id, () => assets.emptyTrash(user.id));

    const row = await t.assetRepo.findOne({ where: { id: asset.id } });
    expect(row).not.toBeNull();
    expect(row?.isTrashed).toBe(false);
  });

  it('permanent delete keeps an asset restored between the pre-check and the delete', async () => {
    const { user, asset } = await seedTrashedOwner();
    const assets = t.app.get(AssetsService);

    await raceRestoreIntoDelete(assets, user.id, asset.id, () =>
      assets.delete(user.id, asset.id),
    );

    const row = await t.assetRepo.findOne({ where: { id: asset.id } });
    expect(row).not.toBeNull();
    expect(row?.isTrashed).toBe(false);
  });
});
