-- revision: hn_0007_route_lines_fast_path
-- Converted from versions/0007_route_lines_fast_path.py downgrade() (str.format resolved). UNVERIFIED.
CREATE OR REPLACE VIEW house_numbering.route_lines WITH (security_invoker=true) AS 
        SELECT r.organization_id,r.project_id,r.id AS route_id,g.geometry,g.content_revision
        FROM house_numbering.routes r
        CROSS JOIN LATERAL (
            SELECT house_numbering.resolve_route_line(array_agg(f.geometry ORDER BY l.ord)) AS geometry,
              CASE WHEN count(*)=1 THEN min(f.content_revision)
                ELSE encode(sha256(convert_to(string_agg((l.v->>'source_id')||':'||(l.v->>'feature_id')||':'||f.content_revision,'|' ORDER BY l.ord),'UTF8')),'hex')
              END AS content_revision
            FROM jsonb_array_elements(CASE WHEN jsonb_array_length(r.segments)>0 THEN r.segments ELSE jsonb_build_array(jsonb_build_object('source_id',r.linked_source_id,'feature_id',r.linked_feature_id)) END) WITH ORDINALITY l(v,ord)
            LEFT JOIN spatial.reference_features f ON f.organization_id=r.organization_id AND f.project_id=r.project_id
              AND f.source_id=(l.v->>'source_id')::uuid AND f.feature_id=l.v->>'feature_id'
            LEFT JOIN spatial.data_sources s ON s.organization_id=r.organization_id AND s.project_id=r.project_id AND s.id=f.source_id
            HAVING bool_and(COALESCE(f.geometry_state='present' AND s.lifecycle='active' AND s.validation_state='ready',false))
        ) g WHERE g.geometry IS NOT NULL;
