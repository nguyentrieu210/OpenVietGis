-- revision: 0046_map_display_config
-- Draft converted from versions/0046_map_display_config.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Never silently discard extended layer data or leave invalid historical rows.

-- Revalidating explicit constraints checks every row regardless of runtime RLS.

CREATE OR REPLACE FUNCTION maps.valid_configuration(v jsonb) RETURNS boolean
        LANGUAGE plpgsql IMMUTABLE SET search_path=pg_catalog AS $$
        DECLARE item jsonb; s jsonb; p jsonb; ids uuid[] := ARRAY[]::uuid[]; ident uuid;
        BEGIN
            IF v IS NULL OR jsonb_typeof(v)<>'object'
                OR NOT v ?& ARRAY['layers','basemap','default_viewpoint']
                OR v-ARRAY['layers','basemap','default_viewpoint']<>'{}'::jsonb
                OR v->'basemap' IS DISTINCT FROM '"grid"'::jsonb
                OR jsonb_typeof(v->'layers')<>'array'
            THEN RETURN false; END IF;
            IF jsonb_array_length(v->'layers')>32 THEN RETURN false; END IF;
            FOR item IN SELECT value FROM jsonb_array_elements(v->'layers') LOOP
                IF jsonb_typeof(item)<>'object'
                    OR NOT item ?& ARRAY['layer_id','visible','style']
                    OR item-ARRAY['layer_id','visible','style']<>'{}'::jsonb
                    OR jsonb_typeof(item->'layer_id')<>'string'
                    OR jsonb_typeof(item->'visible')<>'boolean'
                THEN RETURN false; END IF;
                ident := (item->>'layer_id')::uuid;
                IF ident=ANY(ids) THEN RETURN false; END IF;
                ids := array_append(ids,ident);
                s:=item->'style';
                IF jsonb_typeof(s)<>'object'
                    OR NOT s ?& ARRAY['color','opacity','width','radius']
                    OR s-ARRAY['color','opacity','width','radius']<>'{}'::jsonb
                    OR jsonb_typeof(s->'color')<>'string'
                    OR (s->>'color') !~ '^#[0-9A-F]{6}$'
                    OR NOT maps.valid_number(s->'opacity',0,1)
                    OR NOT maps.valid_number(s->'width',1,12)
                    OR NOT maps.valid_number(s->'radius',2,20)
                THEN RETURN false; END IF;
            END LOOP;
            p:=v->'default_viewpoint';
            IF p='null'::jsonb THEN RETURN true; END IF;
            RETURN COALESCE(
                jsonb_typeof(p)='object'
                AND p ?& ARRAY['longitude','latitude','zoom','bearing','pitch','crs']
                AND p-ARRAY['longitude','latitude','zoom','bearing','pitch','crs']='{}'::jsonb
                AND maps.valid_number(p->'longitude',-180,180)
                AND maps.valid_number(p->'latitude',-85.05112878,85.05112878)
                AND maps.valid_number(p->'zoom',0,22)
                AND maps.valid_number(p->'bearing',-180,180)
                AND maps.valid_number(p->'pitch',0,60)
                AND p->'crs'='4326'::jsonb,false);
        EXCEPTION WHEN invalid_text_representation OR numeric_value_out_of_range
            THEN RETURN false;
        END $$;

ALTER TABLE maps.project_maps DROP CONSTRAINT ck_map_configuration;

ALTER TABLE maps.project_maps ADD CONSTRAINT ck_map_configuration CHECK(maps.valid_configuration(configuration));

ALTER TABLE maps.map_revisions DROP CONSTRAINT ck_map_revision_configurations;

ALTER TABLE maps.map_revisions ADD CONSTRAINT ck_map_revision_configurations CHECK(
        maps.valid_configuration(after_configuration)
        AND (before_configuration IS NULL OR maps.valid_configuration(before_configuration))
        AND (before_configuration IS NULL OR before_configuration<>after_configuration));
