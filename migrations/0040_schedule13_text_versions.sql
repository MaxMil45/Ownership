-- research.sc13d_history@2: one row per filing AND extractor version, so the
-- rows of different rule versions can sit side by side (the table was empty
-- when this ran: @1 never loaded).
ALTER TABLE schedule13_text_filing DROP CONSTRAINT schedule13_text_filing_pkey;
ALTER TABLE schedule13_text_filing ADD PRIMARY KEY (accession, extractor);
