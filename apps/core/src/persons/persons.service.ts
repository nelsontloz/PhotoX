import { Injectable, NotFoundException, BadRequestException } from '@nestjs/common';
import { InjectRepository } from '@nestjs/typeorm';
import { DataSource, In, Repository } from 'typeorm';
import { Person } from '../database/entities';
import { Face } from '../database/entities';
import { refreshPersonFaceCount, countLiveFaces } from '../faces/face-count';
import { findOwnedOr404 } from '../common/asset-ownership';
import type { ApplyClustersDto } from './dto/apply-clusters.dto';
import {
  FACE_CLUSTER_MAX_FACES,
  type PersonDto,
  type PersonListResponse,
} from '@photox/shared-types';

@Injectable()
export class PersonsService {
  constructor(
    @InjectRepository(Person)
    private readonly personRepo: Repository<Person>,
    @InjectRepository(Face)
    private readonly faceRepo: Repository<Face>,
    private readonly dataSource: DataSource,
  ) {}

  async list(userId: string, limit = 20, offset = 0): Promise<PersonListResponse> {
    // shortcut: ordering reads the stored faceCount, which refreshPersonFaceCount updates on face
    // changes but not on asset trash/restore/purge — the order can lag the live counts in that one
    // case. Upgrade: refresh the counters from those asset paths.
    const rows = await this.personRepo.query<(Person & { totalCount?: number })[]>(
      `SELECT p.id, p."userId", p.name, p."coverFaceId", p."clusterLabel",
              p."faceCount", p."createdAt", p."updatedAt",
              COUNT(*) OVER () AS "totalCount"
       FROM persons p
       WHERE p."userId" = $1
       ORDER BY p."faceCount" DESC, p."updatedAt" DESC, p.id
       LIMIT $2 OFFSET $3`,
      [userId, limit, offset],
    );

    // exact live count for this page only; the whole-library aggregate used to run on every page
    const counts = await this.personRepo.query<{ pid: string; cnt: number }[]>(
      `SELECT f."personId" AS pid, COUNT(*)::int AS cnt
       FROM faces f
       INNER JOIN assets a ON a.id = f."assetId"
       WHERE f."personId" = ANY($1::uuid[]) AND f."userId" = $2 AND a."isTrashed" = false
       GROUP BY f."personId"`,
      [rows.map((r) => r.id), userId],
    );
    const liveCounts = new Map(counts.map((c): [string, number] => [c.pid, c.cnt]));

    // the window count rides the page query; an offset past the end still needs the real total
    const total =
      rows.length > 0
        ? Number(rows[0]!.totalCount)
        : await this.personRepo.count({ where: { userId } });

    const persons = rows.map(({ totalCount: _totalCount, ...row }) =>
      this.toListItem({ ...row, faceCount: liveCounts.get(row.id) ?? 0 }),
    );

    return { items: persons, total };
  }

  async getOne(userId: string, id: string): Promise<PersonDto> {
    const person = await findOwnedOr404(this.personRepo, id, userId, 'Person');
    person.faceCount = await countLiveFaces(this.faceRepo, id, userId);
    return this.toListItem(person);
  }

  async update(userId: string, id: string, name: string | null): Promise<PersonDto> {
    const person = await findOwnedOr404(this.personRepo, id, userId, 'Person');
    person.name = name;
    await this.personRepo.save(person);
    // C4: count live (non-trashed) faces like getOne/list — the stored faceCount goes stale
    // as soon as an asset is trashed/deleted, so PATCH must not echo it.
    person.faceCount = await countLiveFaces(this.faceRepo, id, userId);
    return this.toListItem(person);
  }

  // ponytail: worker cluster job applies its whole plan atomically; re-running after a success is a
  // no-op because the worker re-derives the plan and only sends unassigned faces
  async applyClusters(
    userId: string,
    dto: ApplyClustersDto,
  ): Promise<{ created: number; assigned: number }> {
    const items = [...dto.creates, ...dto.attaches];
    const totalFaces = items.reduce((sum, item) => sum + item.faceIds.length, 0);
    if (totalFaces > FACE_CLUSTER_MAX_FACES) {
      throw new BadRequestException(`Too many faces (max ${FACE_CLUSTER_MAX_FACES})`);
    }
    for (const item of items) {
      if (item.coverFaceId && !item.faceIds.includes(item.coverFaceId)) {
        throw new BadRequestException('coverFaceId must be one of the item faceIds');
      }
    }

    const allFaceIds = [...new Set(items.flatMap((item) => item.faceIds))];
    const attachPersonIds = [...new Set(dto.attaches.map((a) => a.personId))];

    return this.dataSource.transaction(async (em) => {
      const faces = allFaceIds.length
        ? await em.find(Face, { where: { id: In(allFaceIds), userId } })
        : [];
      if (faces.length !== allFaceIds.length) throw new NotFoundException('Face not found');

      const attachPersons = attachPersonIds.length
        ? await em.find(Person, { where: { id: In(attachPersonIds), userId } })
        : [];
      if (attachPersons.length !== attachPersonIds.length) {
        throw new NotFoundException('Person not found');
      }

      const createdPersons = dto.creates.length
        ? await em.save(
            dto.creates.map((c) =>
              em.create(Person, { userId, name: null, clusterLabel: c.clusterLabel, faceCount: 0 }),
            ),
          )
        : [];

      const faceById = new Map(faces.map((f) => [f.id, f]));
      const touchedPersonIds = new Set<string>();
      const assignFace = (faceId: string, personId: string) => {
        const face = faceById.get(faceId)!;
        if (face.personId && face.personId !== personId) touchedPersonIds.add(face.personId);
        face.personId = personId;
        touchedPersonIds.add(personId);
      };
      dto.creates.forEach((c, i) =>
        c.faceIds.forEach((fid) => assignFace(fid, createdPersons[i]!.id)),
      );
      dto.attaches.forEach((a) => a.faceIds.forEach((fid) => assignFace(fid, a.personId)));
      if (faces.length) await em.save(faces);

      for (const [i, c] of dto.creates.entries()) {
        if (c.coverFaceId) {
          await em.update(
            Person,
            { id: createdPersons[i]!.id, userId },
            { coverFaceId: c.coverFaceId },
          );
        }
      }
      for (const a of dto.attaches) {
        if (a.coverFaceId) {
          await em.update(Person, { id: a.personId, userId }, { coverFaceId: a.coverFaceId });
        }
      }

      for (const pid of touchedPersonIds) {
        await refreshPersonFaceCount(em.getRepository(Face), em.getRepository(Person), pid, userId);
      }

      return { created: createdPersons.length, assigned: allFaceIds.length };
    });
  }

  // ponytail: a cluster run prunes unnamed persons whose last live face left (manual unassign,
  // re-embed, asset deletion). Trashed assets don't count — same rule as countLiveFaces/the People
  // page — and any leftover face rows (e.g. the person's photos are all in trash) are unassigned so
  // a later restore comes back unassigned instead of dangling at a deleted person. Named persons
  // are curated data (backup restore/merge inserts names without face rows) and are kept even when
  // empty.
  async pruneEmpty(userId: string): Promise<{ deleted: number }> {
    return this.dataSource.transaction(async (em) => {
      const rows: { id: string }[] = await em.query(
        `SELECT p.id FROM persons p
         WHERE p."userId" = $1
           AND p.name IS NULL
           AND NOT EXISTS (
             SELECT 1 FROM faces f
             INNER JOIN assets a ON a.id = f."assetId"
             WHERE f."personId" = p.id AND f."userId" = p."userId" AND a."isTrashed" = false
           )`,
        [userId],
      );
      if (rows.length === 0) return { deleted: 0 };

      const ids = rows.map((r) => r.id);
      await em.update(Face, { personId: In(ids) }, { personId: null });
      await em.delete(Person, { id: In(ids), userId });
      return { deleted: ids.length };
    });
  }

  private toListItem(person: {
    id: string;
    userId: string;
    name: string | null;
    coverFaceId: string | null;
    clusterLabel: string | null;
    faceCount: number;
    createdAt: Date | string;
    updatedAt: Date | string;
  }): PersonDto {
    return {
      ...person,
      createdAt:
        person.createdAt instanceof Date
          ? person.createdAt.toISOString()
          : String(person.createdAt),
      updatedAt:
        person.updatedAt instanceof Date
          ? person.updatedAt.toISOString()
          : String(person.updatedAt),
    };
  }
}
