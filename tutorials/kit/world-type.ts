/** What play.ts needs of a world: where its pages are. ro's world (tutorials/world.ts) starts it. */
export interface World {
  /** The fixture server's address, such as http://127.0.0.1:52011. */
  readonly base: string;
  stop(): Promise<void>;
}
