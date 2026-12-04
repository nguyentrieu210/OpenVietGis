import type {ApiClient} from "../../../../../../packages/client-sdk/src/http";
import type {Message} from "./rules";

type ProjectMessage = {body:string;recipient_id?:string};
type FeatureComment = {body:string;source_id:string;feature_id:string;mention_ids:string[]};

/** The team routes do not offer operation IDs. Bind the accepted response to the submitted thread. */
export async function postProjectMessage(client:ApiClient, base:string, actor:string,
  input:ProjectMessage | FeatureComment, signal:AbortSignal): Promise<void> {
  signal.throwIfAborted();
  const comment="source_id" in input;
  const receipt=await client.request<Message>(base+(comment?"/comments":"/messages"),{
    method:"POST",signal,body:JSON.stringify(input)
  });
  const matches=comment ? receipt.source_id===input.source_id && receipt.feature_id===input.feature_id && receipt.recipient_id===null :
    receipt.recipient_id===(input.recipient_id??null) && receipt.source_id==null && receipt.feature_id==null;
  if(!receipt.id || receipt.author_id!==actor || receipt.body!==input.body || !matches)throw new Error("Unexpected message receipt");
}
