-- AI helper, controller ruling: the built-in Freelancer role does not hold `assistant.use`.
--
-- 0080's top-up gave it to the built-in Freelancer role of existing studios because that role
-- shared Artist's list. It no longer does (`db::roles::FREELANCER_CAPS`: Artist's list less the
-- AI helper). A correction here, not an edit of 0080, so a database that already ran 0080 keeps
-- its checksum. Anyone marked as a freelancer is still refused by the API whatever their role.

delete from app.role_capabilities rc
using app.roles r
where rc.role_id = r.id
  and r.is_builtin and r.builtin_key = 'freelancer'
  and rc.cap_key = 'assistant.use';
