//! Separate, exact test catalogue beside the host result catalogue.
//! (´[PEERNETWORK-schema:storage:mock-state]´)

pub(super) const IDENTITY: &str = "pn-host/oracle-mock/v0#00000004";

pub(super) fn admit_identity(identity: &str) -> Result<(), super::StorageError> {
    if identity == IDENTITY {
        Ok(())
    } else {
        Err(super::StorageError::SchemaIdentity)
    }
}

pub(in crate::storage) const CREATE: &str = r#"
CREATE TABLE public.pn_mock_identity (
 singleton smallint PRIMARY KEY CHECK (singleton=1),
 identity text COLLATE "C" NOT NULL CHECK (identity='pn-host/oracle-mock/v0#00000004')
);
CREATE TABLE public.pn_mock_scopes (
 scope bytea PRIMARY KEY CHECK (octet_length(scope)=32),
 interpretation bytea NOT NULL CHECK (octet_length(interpretation)=32),
 profile integer NOT NULL CHECK (profile=1)
);
CREATE TABLE public.pn_mock_positions (
 scope bytea NOT NULL REFERENCES public.pn_mock_scopes(scope),
 position bytea NOT NULL CHECK (octet_length(position)=32),
 parent bytea NULL CHECK (parent IS NULL OR octet_length(parent)=32),
 depth bigint NOT NULL CHECK (depth BETWEEN 0 AND 4095),
 content bytea NOT NULL CHECK (octet_length(content) BETWEEN 1 AND 65536),
 PRIMARY KEY(scope,position),
 FOREIGN KEY(scope,parent) REFERENCES public.pn_mock_positions(scope,position),
 CHECK ((parent IS NULL) = (depth=0))
);
CREATE TABLE public.pn_mock_revisions (
 scope bytea NOT NULL REFERENCES public.pn_mock_scopes(scope),
 revision bigint NOT NULL CHECK (revision>=0),
 expected bigint NULL,
 frontier bigint NOT NULL CHECK (frontier>=0 AND frontier<=revision),
 target bytea NOT NULL CHECK (octet_length(target) BETWEEN 1 AND 8192),
 PRIMARY KEY(scope,revision), UNIQUE(scope,expected),
 FOREIGN KEY(scope,expected) REFERENCES public.pn_mock_revisions(scope,revision),
 CHECK ((revision=0 AND expected IS NULL AND frontier=0)
     OR (revision>0 AND expected=revision-1))
);
CREATE TABLE public.pn_mock_acceptances (
 scope bytea NOT NULL REFERENCES public.pn_mock_scopes(scope),
 word bytea NOT NULL CHECK (octet_length(word)=32),
 base bytea NOT NULL CHECK (octet_length(base)=32),
 established bigint NOT NULL CHECK (established>0),
 base_index bigint NOT NULL CHECK (base_index BETWEEN 0 AND 4095),
 PRIMARY KEY(scope,word), UNIQUE(scope,established),
 FOREIGN KEY(scope,base) REFERENCES public.pn_mock_positions(scope,position),
 FOREIGN KEY(scope,established) REFERENCES public.pn_mock_revisions(scope,revision)
     DEFERRABLE INITIALLY DEFERRED,
 CONSTRAINT pn_mock_acceptances_nonzero CHECK (word <> decode(repeat('00',32),'hex'))
);
INSERT INTO public.pn_mock_identity(singleton,identity)
VALUES (1,'pn-host/oracle-mock/v0#00000004');
"#;

/// Fixed grants for the isolated fixture login. Runtime never owns the catalogue.
pub(in crate::storage) const GRANT_RUNTIME: &str = r"
DO $grant$ BEGIN
 EXECUTE format('GRANT CONNECT ON DATABASE %I TO pn_mock_runtime', current_database());
END $grant$;
GRANT USAGE ON SCHEMA public TO pn_mock_runtime;
GRANT SELECT ON public.pn_mock_identity, public.pn_mock_scopes,
 public.pn_mock_positions, public.pn_mock_revisions, public.pn_mock_acceptances
 TO pn_mock_runtime;
GRANT INSERT ON public.pn_mock_scopes, public.pn_mock_positions,
 public.pn_mock_revisions, public.pn_mock_acceptances TO pn_mock_runtime;
GRANT MAINTAIN ON public.pn_mock_scopes TO pn_mock_runtime;
";

// Every category is compared against an authored descriptor, not a relation count.
// The runtime does not create, repair or migrate this catalogue.
pub(in crate::storage) const VERIFY: &str = r#"
WITH expected(relation,attribute,ordinal,kind,required,collation_name) AS (VALUES
 ('pn_mock_identity','singleton',1,'smallint',true,''),
 ('pn_mock_identity','identity',2,'text',true,'C'),
 ('pn_mock_scopes','scope',1,'bytea',true,''),
 ('pn_mock_scopes','interpretation',2,'bytea',true,''),
 ('pn_mock_scopes','profile',3,'integer',true,''),
 ('pn_mock_positions','scope',1,'bytea',true,''),
 ('pn_mock_positions','position',2,'bytea',true,''),
 ('pn_mock_positions','parent',3,'bytea',false,''),
 ('pn_mock_positions','depth',4,'bigint',true,''),
 ('pn_mock_positions','content',5,'bytea',true,''),
 ('pn_mock_revisions','scope',1,'bytea',true,''),
 ('pn_mock_revisions','revision',2,'bigint',true,''),
 ('pn_mock_revisions','expected',3,'bigint',false,''),
 ('pn_mock_revisions','frontier',4,'bigint',true,''),
 ('pn_mock_revisions','target',5,'bytea',true,''),
 ('pn_mock_acceptances','scope',1,'bytea',true,''),
 ('pn_mock_acceptances','word',2,'bytea',true,''),
 ('pn_mock_acceptances','base',3,'bytea',true,''),
 ('pn_mock_acceptances','established',4,'bigint',true,''),
 ('pn_mock_acceptances','base_index',5,'bigint',true,'')
), actual AS (
 SELECT c.relname::text AS relation,a.attname::text AS attribute,
        a.attnum::integer AS ordinal,format_type(a.atttypid,a.atttypmod)::text AS kind,
        a.attnotnull AS required,coalesce(coll.collname,'')::text AS collation_name
 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
 JOIN pg_attribute a ON a.attrelid=c.oid
 LEFT JOIN pg_collation coll ON coll.oid=a.attcollation
 WHERE n.nspname='public' AND c.relname IN
   ('pn_mock_identity','pn_mock_scopes','pn_mock_positions',
    'pn_mock_revisions','pn_mock_acceptances')
   AND c.relkind='r' AND a.attnum>0 AND NOT a.attisdropped
)
SELECT (SELECT count(*) FROM expected)=(SELECT count(*) FROM actual)
 AND NOT EXISTS (SELECT * FROM expected EXCEPT SELECT * FROM actual)
 AND NOT EXISTS (SELECT * FROM actual EXCEPT SELECT * FROM expected)
 AND NOT EXISTS (
   WITH expected(relation,definition,kind,is_deferrable,is_deferred) AS (VALUES
 ('pn_mock_acceptances','CHECK (((base_index >= 0) AND (base_index <= 4095)))','c',false,false),
 ('pn_mock_acceptances','CHECK ((established > 0))','c',false,false),
 ('pn_mock_acceptances','CHECK ((octet_length(base) = 32))','c',false,false),
 ('pn_mock_acceptances','CHECK ((octet_length(word) = 32))','c',false,false),
 ('pn_mock_acceptances','CHECK ((word <> decode(repeat(''00''::text, 32), ''hex''::text)))','c',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope, base) REFERENCES pn_mock_positions(scope, "position")','f',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope, established) REFERENCES pn_mock_revisions(scope, revision) DEFERRABLE INITIALLY DEFERRED','f',true,true),
 ('pn_mock_acceptances','NOT NULL base','n',false,false),
 ('pn_mock_acceptances','NOT NULL base_index','n',false,false),
 ('pn_mock_acceptances','NOT NULL established','n',false,false),
 ('pn_mock_acceptances','NOT NULL scope','n',false,false),
 ('pn_mock_acceptances','NOT NULL word','n',false,false),
 ('pn_mock_acceptances','PRIMARY KEY (scope, word)','p',false,false),
 ('pn_mock_acceptances','UNIQUE (scope, established)','u',false,false),
 ('pn_mock_identity','CHECK ((identity = ''pn-host/oracle-mock/v0#00000004''::text))','c',false,false),
 ('pn_mock_identity','CHECK ((singleton = 1))','c',false,false),
 ('pn_mock_identity','NOT NULL identity','n',false,false),
 ('pn_mock_identity','NOT NULL singleton','n',false,false),
 ('pn_mock_identity','PRIMARY KEY (singleton)','p',false,false),
 ('pn_mock_positions','CHECK (((depth >= 0) AND (depth <= 4095)))','c',false,false),
 ('pn_mock_positions','CHECK (((octet_length(content) >= 1) AND (octet_length(content) <= 65536)))','c',false,false),
 ('pn_mock_positions','CHECK (((parent IS NULL) = (depth = 0)))','c',false,false),
 ('pn_mock_positions','CHECK (((parent IS NULL) OR (octet_length(parent) = 32)))','c',false,false),
 ('pn_mock_positions','CHECK ((octet_length("position") = 32))','c',false,false),
 ('pn_mock_positions','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_positions','FOREIGN KEY (scope, parent) REFERENCES pn_mock_positions(scope, "position")','f',false,false),
 ('pn_mock_positions','NOT NULL "position"','n',false,false),
 ('pn_mock_positions','NOT NULL content','n',false,false),
 ('pn_mock_positions','NOT NULL depth','n',false,false),
 ('pn_mock_positions','NOT NULL scope','n',false,false),
 ('pn_mock_positions','PRIMARY KEY (scope, "position")','p',false,false),
 ('pn_mock_revisions','CHECK ((((revision = 0) AND (expected IS NULL) AND (frontier = 0)) OR ((revision > 0) AND (expected = (revision - 1)))))','c',false,false),
 ('pn_mock_revisions','CHECK (((frontier >= 0) AND (frontier <= revision)))','c',false,false),
 ('pn_mock_revisions','CHECK (((octet_length(target) >= 1) AND (octet_length(target) <= 8192)))','c',false,false),
 ('pn_mock_revisions','CHECK ((revision >= 0))','c',false,false),
 ('pn_mock_revisions','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_revisions','FOREIGN KEY (scope, expected) REFERENCES pn_mock_revisions(scope, revision)','f',false,false),
 ('pn_mock_revisions','NOT NULL frontier','n',false,false),
 ('pn_mock_revisions','NOT NULL revision','n',false,false),
 ('pn_mock_revisions','NOT NULL scope','n',false,false),
 ('pn_mock_revisions','NOT NULL target','n',false,false),
 ('pn_mock_revisions','PRIMARY KEY (scope, revision)','p',false,false),
 ('pn_mock_revisions','UNIQUE (scope, expected)','u',false,false),
 ('pn_mock_scopes','CHECK ((octet_length(interpretation) = 32))','c',false,false),
 ('pn_mock_scopes','CHECK ((octet_length(scope) = 32))','c',false,false),
 ('pn_mock_scopes','CHECK ((profile = 1))','c',false,false),
 ('pn_mock_scopes','NOT NULL interpretation','n',false,false),
 ('pn_mock_scopes','NOT NULL profile','n',false,false),
 ('pn_mock_scopes','NOT NULL scope','n',false,false),
 ('pn_mock_scopes','PRIMARY KEY (scope)','p',false,false)
   ), actual AS (
     SELECT c.relname::text,pg_get_constraintdef(k.oid)::text,k.contype::text,
            k.condeferrable,k.condeferred
     FROM pg_catalog.pg_constraint k
     JOIN pg_catalog.pg_class c ON c.oid=k.conrelid
     JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
     WHERE n.nspname='public' AND c.relname IN
       ('pn_mock_identity','pn_mock_scopes','pn_mock_positions',
        'pn_mock_revisions','pn_mock_acceptances')
   )
   SELECT * FROM expected EXCEPT ALL SELECT * FROM actual
 )
 AND NOT EXISTS (
   WITH expected(relation,definition,kind,is_deferrable,is_deferred) AS (VALUES
 ('pn_mock_acceptances','CHECK (((base_index >= 0) AND (base_index <= 4095)))','c',false,false),
 ('pn_mock_acceptances','CHECK ((established > 0))','c',false,false),
 ('pn_mock_acceptances','CHECK ((octet_length(base) = 32))','c',false,false),
 ('pn_mock_acceptances','CHECK ((octet_length(word) = 32))','c',false,false),
 ('pn_mock_acceptances','CHECK ((word <> decode(repeat(''00''::text, 32), ''hex''::text)))','c',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope, base) REFERENCES pn_mock_positions(scope, "position")','f',false,false),
 ('pn_mock_acceptances','FOREIGN KEY (scope, established) REFERENCES pn_mock_revisions(scope, revision) DEFERRABLE INITIALLY DEFERRED','f',true,true),
 ('pn_mock_acceptances','NOT NULL base','n',false,false),
 ('pn_mock_acceptances','NOT NULL base_index','n',false,false),
 ('pn_mock_acceptances','NOT NULL established','n',false,false),
 ('pn_mock_acceptances','NOT NULL scope','n',false,false),
 ('pn_mock_acceptances','NOT NULL word','n',false,false),
 ('pn_mock_acceptances','PRIMARY KEY (scope, word)','p',false,false),
 ('pn_mock_acceptances','UNIQUE (scope, established)','u',false,false),
 ('pn_mock_identity','CHECK ((identity = ''pn-host/oracle-mock/v0#00000004''::text))','c',false,false),
 ('pn_mock_identity','CHECK ((singleton = 1))','c',false,false),
 ('pn_mock_identity','NOT NULL identity','n',false,false),
 ('pn_mock_identity','NOT NULL singleton','n',false,false),
 ('pn_mock_identity','PRIMARY KEY (singleton)','p',false,false),
 ('pn_mock_positions','CHECK (((depth >= 0) AND (depth <= 4095)))','c',false,false),
 ('pn_mock_positions','CHECK (((octet_length(content) >= 1) AND (octet_length(content) <= 65536)))','c',false,false),
 ('pn_mock_positions','CHECK (((parent IS NULL) = (depth = 0)))','c',false,false),
 ('pn_mock_positions','CHECK (((parent IS NULL) OR (octet_length(parent) = 32)))','c',false,false),
 ('pn_mock_positions','CHECK ((octet_length("position") = 32))','c',false,false),
 ('pn_mock_positions','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_positions','FOREIGN KEY (scope, parent) REFERENCES pn_mock_positions(scope, "position")','f',false,false),
 ('pn_mock_positions','NOT NULL "position"','n',false,false),
 ('pn_mock_positions','NOT NULL content','n',false,false),
 ('pn_mock_positions','NOT NULL depth','n',false,false),
 ('pn_mock_positions','NOT NULL scope','n',false,false),
 ('pn_mock_positions','PRIMARY KEY (scope, "position")','p',false,false),
 ('pn_mock_revisions','CHECK ((((revision = 0) AND (expected IS NULL) AND (frontier = 0)) OR ((revision > 0) AND (expected = (revision - 1)))))','c',false,false),
 ('pn_mock_revisions','CHECK (((frontier >= 0) AND (frontier <= revision)))','c',false,false),
 ('pn_mock_revisions','CHECK (((octet_length(target) >= 1) AND (octet_length(target) <= 8192)))','c',false,false),
 ('pn_mock_revisions','CHECK ((revision >= 0))','c',false,false),
 ('pn_mock_revisions','FOREIGN KEY (scope) REFERENCES pn_mock_scopes(scope)','f',false,false),
 ('pn_mock_revisions','FOREIGN KEY (scope, expected) REFERENCES pn_mock_revisions(scope, revision)','f',false,false),
 ('pn_mock_revisions','NOT NULL frontier','n',false,false),
 ('pn_mock_revisions','NOT NULL revision','n',false,false),
 ('pn_mock_revisions','NOT NULL scope','n',false,false),
 ('pn_mock_revisions','NOT NULL target','n',false,false),
 ('pn_mock_revisions','PRIMARY KEY (scope, revision)','p',false,false),
 ('pn_mock_revisions','UNIQUE (scope, expected)','u',false,false),
 ('pn_mock_scopes','CHECK ((octet_length(interpretation) = 32))','c',false,false),
 ('pn_mock_scopes','CHECK ((octet_length(scope) = 32))','c',false,false),
 ('pn_mock_scopes','CHECK ((profile = 1))','c',false,false),
 ('pn_mock_scopes','NOT NULL interpretation','n',false,false),
 ('pn_mock_scopes','NOT NULL profile','n',false,false),
 ('pn_mock_scopes','NOT NULL scope','n',false,false),
 ('pn_mock_scopes','PRIMARY KEY (scope)','p',false,false)
   ), actual AS (
     SELECT c.relname::text,pg_get_constraintdef(k.oid)::text,k.contype::text,
            k.condeferrable,k.condeferred
     FROM pg_catalog.pg_constraint k
     JOIN pg_catalog.pg_class c ON c.oid=k.conrelid
     JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
     WHERE n.nspname='public' AND c.relname IN
       ('pn_mock_identity','pn_mock_scopes','pn_mock_positions',
        'pn_mock_revisions','pn_mock_acceptances')
   )
   SELECT * FROM actual EXCEPT ALL SELECT * FROM expected
 )
 AND EXISTS (
   SELECT 1 FROM pg_catalog.pg_roles r WHERE r.rolname='pn_mock_runtime'
     AND r.rolcanlogin AND NOT r.rolinherit AND NOT r.rolsuper
     AND NOT r.rolcreatedb AND NOT r.rolcreaterole
     AND has_database_privilege(r.oid,current_database(),'CONNECT')
     AND NOT has_database_privilege(r.oid,current_database(),'CREATE')
     AND has_schema_privilege(r.oid,'public','USAGE')
     AND NOT has_schema_privilege(r.oid,'public','CREATE')
 )
 AND (
   SELECT bool_and(
      has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'SELECT')
      AND has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'INSERT')
          = (c.relname <> 'pn_mock_identity')
      AND has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'MAINTAIN')
          = (c.relname = 'pn_mock_scopes')
      AND NOT has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'UPDATE')
      AND NOT has_any_column_privilege('pn_mock_runtime',c.oid,'UPDATE')
      AND NOT has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'DELETE')
      AND NOT has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'TRUNCATE')
      AND NOT has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'TRIGGER')
      AND NOT has_table_privilege('pn_mock_runtime',format('public.%I',c.relname),'REFERENCES')
      AND NOT has_any_column_privilege('pn_mock_runtime',c.oid,'REFERENCES')
      AND (c.relname <> 'pn_mock_identity'
           OR NOT has_any_column_privilege('pn_mock_runtime',c.oid,'INSERT'))
      AND NOT pg_has_role('pn_mock_runtime',c.relowner,'MEMBER')
      AND c.relowner <> (SELECT oid FROM pg_roles WHERE rolname='pn_mock_runtime')
   ) FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
   WHERE n.nspname='public' AND c.relname IN
     ('pn_mock_identity','pn_mock_scopes','pn_mock_positions',
      'pn_mock_revisions','pn_mock_acceptances')
 )
"#;
