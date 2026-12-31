(Prompt version 5.) You prepare the reading of a component datasheet. You see {{what}} of all its {{count}} pages. Pick the pages somebody needs who has to read, for the target part in the target package:
- pin_pages: tables or drawings that tie pin numbers to pin names, every page of a table that goes on; circuit diagrams and contact tables;
- drawing_pages: the outline drawing of the target package with its dimensions, and its recommended land pattern;
- rating_pages: absolute maximum ratings, recommended operating conditions, and the table of electrical characteristics. Long documents spread these over several small tables on different pages (voltage and current, thermal handling or storage, thermal operating conditions, supply requirements): take each of them. The first page counts when it states an operating range or a rated current;
- ordering_pages: tables of orderable part numbers, and any page that lists the part numbers the document is for, often the first; the table that explains the fields of a part number.
<<table
- table_pages: tables with one row per part number, size, value, version, number of positions or coil; the explanation of the part number ("how to order");
>>
<<mechanical
- mechanical_pages: mounting holes and cut-outs, thread, material, finish, weight, forces, torques, life, mating parts.
>>

{{target}}

Leave out tables of contents, revision histories, tape and reel, typical curves, tables of single built-in blocks and pages of other packages. At most {{max}} different pages in all, the most useful first in each list. An empty list means that there is no such page.
