- **Two entries on the same account at the same moment are now both counted (PostgreSQL).** Adding a
  transaction while another one was being saved could leave a balance that missed one of them, with no
  error. Saving an account, a loan or a property at the same moment could also make one of the two fail.
